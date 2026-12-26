//! [`EditEngine`]: the VS Code-style keymap's own pieces on top of
//! `quadraui-text`'s buffer/selection/key/effect seam — the
//! [`HostContext`] options its grammar reads, and the engine itself.
//!
//! The grammar implemented here covers char/word/line/document motions
//! (arrows, `Ctrl+Left`/`Right` word, `Home`/`End` with smart-Home,
//! `Ctrl+Home`/`End`, `PageUp`/`PageDown`), `Shift+...` selection extension
//! of each of those motions, the two whole-span selection commands
//! (`Ctrl+L` select line, `Ctrl+A` select all), clipboard copy/cut/paste
//! (`Ctrl+C`/`Ctrl+X`/`Ctrl+V`), word-level delete (`Ctrl+Backspace`/
//! `Ctrl+Delete`), the line-shaping commands (`Alt+Up`/`Down` move,
//! `Shift+Alt+Up`/`Down` copy, `Ctrl+Shift+K` delete, `Ctrl+Enter`/
//! `Ctrl+Shift+Enter` insert below/above, `Ctrl+]`/`Ctrl+[` indent/outdent),
//! comment toggling (`Ctrl+/`, plus the `Ctrl+K` chord's `Ctrl+C`/`Ctrl+U`),
//! and `Ctrl+G` go-to-line, handed to the host as an [`Effect::HostCommand`]
//! since this engine has no text input of its own to collect a line number.
//!
//! Undo: `Ctrl+Z` returns [`Effect::Undo`], `Ctrl+Y`/`Ctrl+Shift+Z`
//! [`Effect::Redo`]. Typing coalesces into one undo step per burst, with
//! VS Code's own undo stops: a burst is bracketed by
//! [`Effect::UndoGroupBegin`]/[`Effect::UndoGroupEnd`] left open across
//! calls, and ends at any non-typing key, a cursor the host moved itself,
//! a switch between typing, typing a space and deleting, or (when
//! [`HostContext::undo_stop_pause`] is set) a pause.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use quadraui_text::{
    Edit, Effect, Key, KeyOutcome, Modifiers, NamedKey, Pos, Range, Selection, Selections,
    TextBuffer,
};

use crate::comment::{self, CommentStyleOwned};

/// Host options this keymap's grammar reads, named after the VS Code
/// setting they mirror.
///
/// Not every option here is consulted by this crate's current minimal
/// grammar's test surface, but each is already load-bearing for the
/// motions it names — `word_separators` for `Ctrl+Left`/`Right`,
/// `viewport_rows` for `PageUp`/`PageDown`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct HostContext {
    /// `editor.wordSeparators` — characters that end a word run on their
    /// own (each its own word) rather than extending it, for `Ctrl+Left`/
    /// `Ctrl+Right` word motions. Anything not in this set and not
    /// whitespace is a word character.
    pub word_separators: String,
    /// Visible rows in the host's viewport, for `PageUp`/`PageDown`.
    pub viewport_rows: usize,
    /// `editor.indentSize` — columns one `Ctrl+]`/`Ctrl+[`/`Tab`/
    /// `Shift+Tab` step adds or removes when a line's leading whitespace is
    /// spaces, and the spacing of the stops `Tab` inserts spaces up to.
    pub indent_size: usize,
    /// `editor.tabSize` — how many columns a `\t` occupies on screen. Read
    /// wherever a visual column matters: the tab stop `Tab` inserts up to,
    /// and the goal column `Up`/`Down`/`PageUp`/`PageDown` hold across
    /// lines indented with a mix of tabs and spaces.
    pub tab_size: usize,
    /// `editor.insertSpaces` — `Ctrl+]` inserts `indent_size` spaces when
    /// `true`, or a single `\t` when `false`. `Ctrl+[` always removes a
    /// leading `\t` first regardless of this setting (a tab-indented line
    /// dedents the same way under either setting), falling back to up to
    /// `indent_size` leading spaces only when there's no leading `\t`.
    pub insert_spaces: bool,
    /// The buffer's LSP language ID (`"rust"`, `"python"`, ...), read by
    /// `Ctrl+/` and the `Ctrl+K` chord's `Ctrl+C`/`Ctrl+U` to resolve this
    /// language's comment markers via [`comment::resolve_comment_style`].
    /// An ID this crate's built-in table and `comment_overrides` both miss
    /// falls back to a `#` line comment.
    pub language_id: String,
    /// Per-language comment-marker overrides, consulted before the
    /// built-in table — a host's own language configuration (or one this
    /// crate's table doesn't yet name) takes precedence this way.
    pub comment_overrides: HashMap<String, CommentStyleOwned>,
    /// The host's language rule for `Enter`'s auto-indent, consulted before
    /// the built-in bracket rule (see [`EnterRule`]). `None` uses the
    /// built-in rule alone.
    pub enter_rule: Option<EnterRule>,
    /// How long a pause in typing ends the current undo step, so the next
    /// key starts a fresh one. `None` (the default, matching VS Code) means
    /// no pause ever does: only the undo stops [`EditEngine::handle_key`]
    /// documents end a burst.
    pub undo_stop_pause: Option<Duration>,
}

impl Default for HostContext {
    /// VS Code's own default `editor.wordSeparators`, `editor.indentSize`
    /// and `editor.insertSpaces` values, and a reasonable terminal/editor
    /// viewport height. No language ID or comment overrides — a host sets
    /// `language_id` once it knows the buffer's language.
    fn default() -> Self {
        Self {
            word_separators: "`~!@#$%^&*()-=+[{]}\\|;:'\",.<>/?".to_string(),
            viewport_rows: 24,
            indent_size: 4,
            tab_size: 4,
            insert_spaces: true,
            language_id: String::new(),
            comment_overrides: HashMap::new(),
            enter_rule: None,
            undo_stop_pause: None,
        }
    }
}

/// How `Enter` adjusts the new line's indentation relative to the line it
/// splits — VS Code's `IndentAction`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum IndentAction {
    /// The new line keeps the current line's indentation.
    None,
    /// The new line is indented one level deeper than the current line.
    Indent,
    /// The cursor lands on a new line indented one level deeper, and the
    /// text after the cursor moves to a further line at the current
    /// line's indentation — `Enter` between `{` and `}`.
    IndentOutdent,
    /// The new line is indented one level shallower than the current line.
    Outdent,
}

/// What an [`EnterRule`] sees of the line `Enter` is about to split.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct EnterContext<'a> {
    /// [`HostContext::language_id`].
    pub language_id: &'a str,
    /// The line's text before the cursor (before the selection's start,
    /// when the selection is non-empty).
    pub before: &'a str,
    /// The line's text after the cursor (after the selection's end).
    pub after: &'a str,
}

/// The closure an [`EnterRule`] wraps.
type EnterRuleFn = dyn Fn(&EnterContext<'_>) -> Option<IndentAction> + Send + Sync;

/// A host's language-specific `Enter` rule — VS Code's `onEnterRules`.
/// Returns the [`IndentAction`] for the line described by its
/// [`EnterContext`], or `None` to fall back to the built-in rule (indent
/// after a line ending in `(`, `[` or `{`, and split an empty bracket pair
/// across three lines).
///
/// Two `EnterRule`s compare equal only when they are clones of the same
/// rule.
#[derive(Clone)]
pub struct EnterRule(Arc<EnterRuleFn>);

impl EnterRule {
    /// Wraps `rule` as a [`HostContext::enter_rule`].
    pub fn new(
        rule: impl Fn(&EnterContext<'_>) -> Option<IndentAction> + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(rule))
    }

    /// Runs the rule on `cx`.
    pub fn apply(&self, cx: &EnterContext<'_>) -> Option<IndentAction> {
        (self.0)(cx)
    }
}

impl fmt::Debug for EnterRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("EnterRule(..)")
    }
}

impl PartialEq for EnterRule {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for EnterRule {}

/// A position's character class for word motions: whitespace, a "word"
/// character (anything not whitespace and not a configured word
/// separator), or a separator (its own single-character class, so a run
/// of punctuation stops at each character the way VS Code's own word
/// motion does).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Blank,
    Word,
    Separator,
}

impl HostContext {
    fn char_class(&self, c: char) -> CharClass {
        if c.is_whitespace() {
            CharClass::Blank
        } else if self.word_separators.contains(c) {
            CharClass::Separator
        } else {
            CharClass::Word
        }
    }
}

/// The edit engine. Holds no buffer or selections of its own — every call
/// takes the host's [`TextBuffer`] and [`Selections`] by reference, so one
/// engine can drive any buffer/selection pair — but does hold the state
/// that spans keystrokes: whether the previous key was `Ctrl+K`, awaiting
/// the chord's second key, and each cursor's goal column for vertical
/// motion. Callers must not assume it stays this shape.
#[derive(Debug, Clone, PartialEq)]
pub struct EditEngine {
    /// Set by a plain `Ctrl+K`; the next [`EditEngine::handle_key`] call
    /// consumes it (whether or not that key completes a known chord) and
    /// clears it, so a chord is never left pending across more than one
    /// further keystroke.
    pending_ctrl_k: bool,
    /// Every key (with its modifiers) dispatched since the current attempt
    /// began — cleared at the start of a fresh key whenever
    /// [`Self::pending_ctrl_k`] was `false` beforehand, so it always holds
    /// exactly the keys that led to whatever [`Self::last_outcome`] this
    /// call ends up reporting.
    chord_log: Vec<(Key, Modifiers)>,
    /// [`Self::last_key_outcome`]'s backing field.
    last_outcome: KeyOutcome,
    /// The sticky goal column of every selection, by index, after the most
    /// recent vertical motion: the `head` that motion left and the visual
    /// column it is aiming for. A further vertical motion reuses an entry
    /// only while the selection count is unchanged and that selection's
    /// `head` is still where the motion left it, so a host that moves the
    /// selections itself between calls simply starts a fresh goal. Every
    /// key that is not a vertical motion clears it.
    goals: Vec<(Pos, usize)>,
    /// The typing burst whose [`Effect::UndoGroupBegin`] this engine has
    /// returned without a matching [`Effect::UndoGroupEnd`] yet — `None`
    /// when no burst's group is open.
    burst: Option<TypingBurst>,
    /// Set by [`Self::undo_effects_before_key`]: the [`TypingKind`] it
    /// resolved for the key the next [`Self::handle_key`] call runs (`None`
    /// inside for a key that is not typing), so that call doesn't resolve
    /// the undo stop a second time. `None` when no such call is pending.
    prepared: Option<Option<TypingKind>>,
}

/// What kind of typing edit a key makes, for VS Code's undo stops — its
/// `EditOperationType` for typing and deleting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TypingKind {
    /// Any typed character other than a space.
    Other,
    /// A space typed after something that was not a space.
    FirstSpace,
    /// A space typed right after another space.
    ConsecutiveSpace,
    /// Plain `Backspace`.
    DeletingLeft,
    /// Plain `Delete`.
    DeletingRight,
}

impl TypingKind {
    /// VS Code's `normalizeOperationType`: both space kinds compare equal.
    fn normalized(self) -> Self {
        match self {
            Self::FirstSpace | Self::ConsecutiveSpace => Self::FirstSpace,
            other => other,
        }
    }

    /// VS Code's `shouldPushStackElementBetween` for two typing edits in a
    /// row: no stop right after a first space (`abc |d` stays one step),
    /// otherwise a stop wherever the normalized kind changes.
    fn stops_before(self, next: Self) -> bool {
        self != Self::FirstSpace && self.normalized() != next.normalized()
    }
}

/// The burst [`EditEngine::burst`] has open: the kind of its last edit,
/// the selections that edit left (a host moving them itself ends the
/// burst), and when it was made, kept only while
/// [`HostContext::undo_stop_pause`] is set.
#[derive(Debug, Clone, PartialEq)]
struct TypingBurst {
    kind: TypingKind,
    selections: Selections,
    at: Option<Instant>,
}

impl Default for EditEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl EditEngine {
    /// A fresh engine, with no `Ctrl+K` chord pending.
    pub fn new() -> Self {
        Self {
            pending_ctrl_k: false,
            chord_log: Vec::new(),
            last_outcome: KeyOutcome::Consumed,
            goals: Vec::new(),
            burst: None,
            prepared: None,
        }
    }

    /// The undo-group effects `key` needs *before* its edit lands, for a
    /// host whose effects are applied after [`Self::handle_key`] returns
    /// and whose undo groups would otherwise take the edit into the wrong
    /// step: an [`Effect::UndoGroupEnd`] closing the typing burst this key
    /// ends, then an [`Effect::UndoGroupBegin`] if `key` starts a new one.
    /// Call it with the same `key`, `mods`, `sel` and `ctx` right before
    /// [`Self::handle_key`], and apply what it returns first; that
    /// `handle_key` call then returns no undo-group effects of its own. A
    /// host that never calls this gets the same effects at the front of
    /// `handle_key`'s own result instead.
    pub fn undo_effects_before_key(
        &mut self,
        key: &Key,
        mods: Modifiers,
        sel: &Selections,
        ctx: &HostContext,
    ) -> Vec<Effect> {
        let (effects, kind) = self.resolve_undo_stop(key, mods, sel, ctx);
        self.prepared = Some(kind);
        effects
    }

    /// Closes the typing burst's undo group, if one is open — returning the
    /// [`Effect::UndoGroupEnd`] that does it — for a host about to stop
    /// driving this engine (a keymap switch), which would otherwise leave
    /// the group open for good.
    pub fn close_undo_group(&mut self) -> Vec<Effect> {
        self.prepared = None;
        match self.burst.take() {
            Some(_) => vec![Effect::UndoGroupEnd],
            None => Vec::new(),
        }
    }

    /// The [`TypingKind`] `key` makes, or `None` when it is not a typing
    /// edit (a command, a motion, `Enter`, `Tab`, the second key of a
    /// `Ctrl+K` chord). A space's kind depends on the burst before it.
    fn typing_kind(&self, key: &Key, mods: Modifiers) -> Option<TypingKind> {
        if self.pending_ctrl_k || mods.ctrl || mods.alt || mods.cmd {
            return None;
        }
        match key {
            Key::Char(' ') => Some(match self.burst.as_ref().map(|b| b.kind) {
                Some(TypingKind::FirstSpace | TypingKind::ConsecutiveSpace) => {
                    TypingKind::ConsecutiveSpace
                }
                _ => TypingKind::FirstSpace,
            }),
            Key::Char(_) => Some(TypingKind::Other),
            Key::Named(NamedKey::Backspace) => Some(TypingKind::DeletingLeft),
            Key::Named(NamedKey::Delete) => Some(TypingKind::DeletingRight),
            _ => None,
        }
    }

    /// Decides whether `key` continues the open typing burst, returning
    /// the undo-group effects that must apply before its edit and the
    /// [`TypingKind`] it makes. A burst continues only while the next key
    /// is typing too, `sel` is exactly where the burst's last edit left
    /// it, the kinds don't call for a stop between them
    /// ([`TypingKind::stops_before`]), and no
    /// [`HostContext::undo_stop_pause`] has passed since.
    fn resolve_undo_stop(
        &mut self,
        key: &Key,
        mods: Modifiers,
        sel: &Selections,
        ctx: &HostContext,
    ) -> (Vec<Effect>, Option<TypingKind>) {
        let kind = self.typing_kind(key, mods);
        let continues = match (&self.burst, kind) {
            (Some(burst), Some(next)) => {
                burst.selections == *sel
                    && !burst.kind.stops_before(next)
                    && match (ctx.undo_stop_pause, burst.at) {
                        (Some(pause), Some(at)) => at.elapsed() < pause,
                        (Some(_), None) => false,
                        (None, _) => true,
                    }
            }
            _ => false,
        };
        let mut effects = Vec::new();
        if !continues {
            if self.burst.take().is_some() {
                effects.push(Effect::UndoGroupEnd);
            }
            if kind.is_some() {
                effects.push(Effect::UndoGroupBegin);
            }
        }
        (effects, kind)
    }

    /// Whether the key (or key sequence) the most recent
    /// [`Self::handle_key`] call dispatched was consumed by a complete
    /// command, is still pending on `Ctrl+K`'s second key, or matched no
    /// binding in this crate's grammar at all — a host's fallback path for
    /// running its own bindings for exactly the keys this crate declined,
    /// rather than guessing from an empty effect list (which a recognised
    /// no-op also returns). [`KeyOutcome::Consumed`] before the first
    /// call.
    pub fn last_key_outcome(&self) -> KeyOutcome {
        self.last_outcome.clone()
    }

    /// Reports [`Self::chord_log`] as this call's [`KeyOutcome::Unhandled`]
    /// result.
    fn mark_unhandled(&mut self) {
        self.last_outcome = KeyOutcome::Unhandled(self.chord_log.clone());
    }

    /// Handles one key (plus the modifiers held alongside it), moving
    /// every selection in `sel` in place and returning the [`Effect`]s the
    /// host should carry out, in order.
    ///
    /// Every motion below moves `head`; with `Shift` held it extends the
    /// selection (`anchor` stays put), otherwise it collapses to a cursor
    /// at the new position — the VS Code convention this keymap mirrors.
    /// Plain `Left`/`Right` (no `Ctrl`) are the one exception: on a
    /// non-empty selection they collapse to the selection's start/end
    /// without moving, rather than moving `head` first — also VS Code's
    /// convention. `Ctrl+L` and `Ctrl+A` set a whole-span selection
    /// directly rather than moving `head` from where it was, so
    /// `mods.shift` plays no part in those two.
    ///
    /// `Ctrl+C`/`Ctrl+X` copy/cut every selection (or, for a selection
    /// collapsed to a cursor, that cursor's whole line) and return an
    /// [`Effect::ClipboardSet`]; `Ctrl+V` returns [`Effect::ClipboardGet`]
    /// and expects the host to deliver the clipboard text back out-of-band
    /// through [`EditEngine::paste`] once it has it, per that effect's own
    /// contract. `Ctrl+Backspace`/`Ctrl+Delete` delete the word behind/
    /// ahead of each cursor (or, on a non-empty selection, the selection
    /// itself), reusing the same word-boundary classification as
    /// `Ctrl+Left`/`Ctrl+Right`.
    ///
    /// `Alt+Up`/`Alt+Down` move every selection's touched lines up/down by
    /// one; `Shift+Alt+Up`/`Shift+Alt+Down` duplicate them in place, above
    /// or below. `Ctrl+Shift+K` deletes every touched line outright.
    /// `Ctrl+Enter`/`Ctrl+Shift+Enter` insert a blank line below/above each
    /// selection's own `head` line, ignoring the rest of its span (VS
    /// Code's own behaviour — these two don't care what's selected).
    /// `Ctrl+]`/`Ctrl+[` indent/outdent every touched line by
    /// [`HostContext::indent_size`]. `Ctrl+G` returns
    /// [`Effect::HostCommand`] naming `"goToLine"` with no arguments: this
    /// engine has no text input of its own to collect the target line
    /// number, so the host prompts for it and drives the jump itself (e.g.
    /// via [`Effect::Jump`] once it has the number).
    ///
    /// `Ctrl+/` toggles line (or, for a language with none, block) comments
    /// on every touched line, per [`HostContext::language_id`]'s resolved
    /// comment style. A plain `Ctrl+K` marks a chord as pending rather than
    /// acting immediately; the very next call checks that first and, if
    /// it's set, dispatches on this call's own key instead of running the
    /// match below — `Ctrl+C`/`Ctrl+U` both run the same toggle as
    /// `Ctrl+/` (VS Code's `Ctrl+K Ctrl+C` "Add Line Comment" and
    /// `Ctrl+K Ctrl+U` "Remove Line Comment" bottom out in the same toggle
    /// any other editor's single comment command would), and every other
    /// second key is simply ignored. Either way the chord is consumed
    /// after one further keystroke, never left pending across more than
    /// that.
    ///
    /// Any plain character (no `Ctrl`/`Alt`/`Cmd`; `Shift` only changes
    /// which character the host resolved, not how it's handled) and plain
    /// `Enter` insert that character/`"\n"` in place of every selection's
    /// own span, same as [`EditEngine::paste`]'s charwise case — including
    /// with more than one selection active, each cursor typing
    /// independently of the others. Plain `Backspace`/`Delete` (no
    /// modifiers) delete one character behind/ahead of each cursor, or
    /// that selection's own span if it's non-empty.
    ///
    /// `Up`/`Down`/`PageUp`/`PageDown` keep a goal column per cursor: each
    /// cursor aims for the visual column (per [`HostContext::tab_size`]) it
    /// had when the run of vertical motions began, so passing through a
    /// short or blank line doesn't lose it. Any other key ends the run.
    ///
    /// `Tab` inserts spaces up to the next [`HostContext::indent_size`]
    /// stop (or a `\t` when [`HostContext::insert_spaces`] is `false`) at
    /// every cursor, replacing a selection within one line; when any
    /// selection spans more than one line, or covers a whole line, it
    /// indents every touched line instead, the same as `Ctrl+]`.
    /// `Shift+Tab` (or a backend's `BackTab`) outdents every touched line,
    /// the same as `Ctrl+[`. Plain `Enter` copies the current line's
    /// indentation onto the new line and applies an [`IndentAction`] from
    /// [`HostContext::enter_rule`] or, failing that, the built-in bracket
    /// rule.
    ///
    /// `Ctrl+D` adds the next occurrence of the primary selection's text as
    /// a new, primary selection (selecting the word under the cursor
    /// first, if the primary is still a plain cursor); `Ctrl+Shift+L`
    /// selects every occurrence at once. `Ctrl+Alt+Up`/`Ctrl+Alt+Down` add
    /// a cursor directly above/below every cursor already active, at the
    /// same column. `Escape` with more than one selection drops every
    /// extra one, keeping only the primary — VS Code's own
    /// "Remove Secondary Cursors".
    ///
    /// `Ctrl+Z` returns [`Effect::Undo`] and `Ctrl+Y`/`Ctrl+Shift+Z`
    /// [`Effect::Redo`], one step each; the host keeps the history. Typing
    /// (plain characters, plain `Backspace`/`Delete`) groups into one undo
    /// step per burst, at every cursor at once: the burst's first key
    /// returns [`Effect::UndoGroupBegin`] and the group stays open across
    /// calls until a key ends it, which returns [`Effect::UndoGroupEnd`]
    /// first. VS Code's undo stops end a burst: any key that is not typing
    /// (a motion, a command, `Enter`, `Tab`, `Ctrl+Z` itself), `sel` no
    /// longer being where the burst's last edit left it (the host moved the
    /// cursor), a switch between typing and deleting or between `Backspace`
    /// and `Delete`, a space typed after a non-space (so `hello world`
    /// undoes as ` world`, then `hello`), a non-space typed after two or
    /// more spaces, and a pause of [`HostContext::undo_stop_pause`]. The
    /// undo-group effects come first in the result; a host that applies
    /// effects only after the edit has landed calls
    /// [`Self::undo_effects_before_key`] first instead.
    pub fn handle_key<B: TextBuffer>(
        &mut self,
        key: Key,
        mods: Modifiers,
        buf: &mut B,
        sel: &mut Selections,
        ctx: &HostContext,
    ) -> Vec<Effect> {
        let (mut effects, kind) = match self.prepared.take() {
            Some(kind) => (Vec::new(), kind),
            None => self.resolve_undo_stop(&key, mods, sel, ctx),
        };
        effects.extend(self.dispatch_key(key, mods, buf, sel, ctx));
        if let Some(kind) = kind {
            self.burst = Some(TypingBurst {
                kind,
                selections: sel.clone(),
                at: ctx.undo_stop_pause.map(|_| Instant::now()),
            });
        }
        effects
    }

    /// [`Self::handle_key`]'s dispatch, after the undo stop for `key` has
    /// been resolved.
    fn dispatch_key<B: TextBuffer>(
        &mut self,
        key: Key,
        mods: Modifiers,
        buf: &mut B,
        sel: &mut Selections,
        ctx: &HostContext,
    ) -> Vec<Effect> {
        // [`Self::last_key_outcome`]'s bookkeeping: `Consumed` is this
        // call's default, corrected below once dispatch has actually run.
        // `Self::chord_log` tracks the running sequence, reset whenever the
        // previous call left nothing pending (a fresh attempt starting).
        if !self.pending_ctrl_k {
            self.chord_log.clear();
        }
        self.chord_log.push((key.clone(), mods));
        self.last_outcome = KeyOutcome::Consumed;
        if self.pending_ctrl_k {
            self.pending_ctrl_k = false;
            let plain_ctrl = mods.ctrl && !mods.shift && !mods.alt && !mods.cmd;
            if !(plain_ctrl && matches!(key, Key::Char('c' | 'C' | 'u' | 'U'))) {
                // `Ctrl+K` followed by anything else: this crate
                // implements no completion for it, so the whole chord is
                // unhandled — a host runs its own `Ctrl+K`-prefixed
                // binding for exactly these two keys.
                self.mark_unhandled();
            }
            return vscode_ctrl_k_dispatch(key, mods, buf, sel, ctx);
        }
        let shift = mods.shift;
        let plain_ctrl = mods.ctrl && !mods.shift && !mods.alt && !mods.cmd;
        // Undo/redo accept `Cmd` alongside `Ctrl` (without `Alt`) so macOS's
        // own `Cmd+Z`/`Cmd+Shift+Z`/`Cmd+Y` keep working, matching
        // `EditIntent::from_key`'s convention for undo elsewhere in the
        // repo.
        let ctrl_or_cmd = (mods.ctrl || mods.cmd) && !mods.alt;
        let plain_ctrl_or_cmd = ctrl_or_cmd && !mods.shift;
        let shift_ctrl_or_cmd = ctrl_or_cmd && mods.shift;
        let plain_alt = mods.alt && !mods.ctrl && !mods.shift && !mods.cmd;
        let shift_alt = mods.alt && mods.shift && !mods.ctrl && !mods.cmd;
        let ctrl_alt = mods.ctrl && mods.alt && !mods.cmd;
        let no_text_mods = !mods.ctrl && !mods.alt && !mods.cmd;
        let vertical = !mods.ctrl
            && !mods.alt
            && !mods.cmd
            && matches!(
                key,
                Key::Named(NamedKey::Up | NamedKey::Down | NamedKey::PageUp | NamedKey::PageDown)
            );
        if !vertical {
            self.goals.clear();
        }
        match key {
            Key::Named(NamedKey::Escape) if sel.len() > 1 => {
                sel.retain_primary_only();
            }
            Key::Char('d') | Key::Char('D') if plain_ctrl => {
                vscode_ctrl_d(buf, ctx, sel);
            }
            Key::Char('l') | Key::Char('L')
                if mods.ctrl && mods.shift && !mods.alt && !mods.cmd =>
            {
                vscode_select_all_occurrences(buf, ctx, sel);
            }
            Key::Named(NamedKey::Up) if ctrl_alt => vscode_add_cursor_above(buf, sel),
            Key::Named(NamedKey::Down) if ctrl_alt => vscode_add_cursor_below(buf, sel),
            Key::Char('z') | Key::Char('Z') if plain_ctrl_or_cmd => {
                return vec![Effect::Undo { count: 1 }];
            }
            Key::Char('y') | Key::Char('Y') if plain_ctrl_or_cmd => {
                return vec![Effect::Redo { count: 1 }];
            }
            Key::Char('z') | Key::Char('Z') if shift_ctrl_or_cmd => {
                return vec![Effect::Redo { count: 1 }];
            }
            Key::Char('c') | Key::Char('C') if plain_ctrl => {
                return vscode_copy(buf, sel);
            }
            Key::Char('x') | Key::Char('X') if plain_ctrl => {
                return vscode_cut(buf, sel);
            }
            Key::Char('v') | Key::Char('V') if plain_ctrl => {
                return vec![Effect::ClipboardGet];
            }
            Key::Named(NamedKey::Delete) if plain_ctrl => {
                delete_word_forward(buf, ctx, sel);
            }
            Key::Named(NamedKey::Backspace) if plain_ctrl => {
                delete_word_backward(buf, ctx, sel);
            }
            Key::Named(NamedKey::Left) if mods.ctrl => {
                move_or_extend(sel, shift, |pos| word_backward(buf, ctx, pos))
            }
            Key::Named(NamedKey::Right) if mods.ctrl => {
                move_or_extend(sel, shift, |pos| word_forward(buf, ctx, pos))
            }
            Key::Named(NamedKey::Home) if mods.ctrl => move_or_extend(sel, shift, |_| doc_start()),
            Key::Named(NamedKey::End) if mods.ctrl => move_or_extend(sel, shift, |_| doc_end(buf)),
            Key::Named(NamedKey::Up) if plain_alt => vscode_move_lines_up(buf, sel),
            Key::Named(NamedKey::Down) if plain_alt => vscode_move_lines_down(buf, sel),
            Key::Named(NamedKey::Up) if shift_alt => vscode_copy_lines_up(buf, sel),
            Key::Named(NamedKey::Down) if shift_alt => vscode_copy_lines_down(buf, sel),
            Key::Named(NamedKey::Left) => {
                move_or_collapse(sel, shift, Edge::Start, |pos| move_char_left(buf, pos))
            }
            Key::Named(NamedKey::Right) => {
                move_or_collapse(sel, shift, Edge::End, |pos| move_char_right(buf, pos))
            }
            Key::Named(NamedKey::Up) if vertical => {
                self.move_vertically(buf, sel, ctx, shift, |line| line.checked_sub(1));
            }
            Key::Named(NamedKey::Down) if vertical => {
                let count = buf.line_count();
                self.move_vertically(buf, sel, ctx, shift, |line| {
                    (line + 1 < count).then_some(line + 1)
                });
            }
            Key::Named(NamedKey::Up) => move_or_extend(sel, shift, |pos| move_line_up(buf, pos)),
            Key::Named(NamedKey::Down) => {
                move_or_extend(sel, shift, |pos| move_line_down(buf, pos))
            }
            Key::Named(NamedKey::Home) => move_or_extend(sel, shift, |pos| smart_home(buf, pos)),
            Key::Named(NamedKey::End) => move_or_extend(sel, shift, |pos| line_end(buf, pos)),
            Key::Named(NamedKey::PageUp) if vertical => {
                let rows = ctx.viewport_rows;
                self.move_vertically(buf, sel, ctx, shift, |line| Some(line.saturating_sub(rows)));
            }
            Key::Named(NamedKey::PageDown) if vertical => {
                let rows = ctx.viewport_rows;
                let max_line = buf.line_count().saturating_sub(1);
                self.move_vertically(buf, sel, ctx, shift, |line| {
                    Some((line + rows).min(max_line))
                });
            }
            Key::Named(NamedKey::PageUp) => {
                move_or_extend(sel, shift, |pos| page_up(buf, ctx, pos))
            }
            Key::Named(NamedKey::PageDown) => {
                move_or_extend(sel, shift, |pos| page_down(buf, ctx, pos))
            }
            Key::Char('l') | Key::Char('L') if mods.ctrl && !mods.shift && !mods.alt => {
                sel.map(|s| select_line(buf, s));
            }
            Key::Char('a') | Key::Char('A') if mods.ctrl && !mods.shift && !mods.alt => {
                *sel = Selections::single(Selection::new(doc_start(), doc_end(buf)));
            }
            Key::Char('k') | Key::Char('K') if mods.ctrl && mods.shift && !mods.alt => {
                vscode_delete_lines(buf, sel);
            }
            Key::Named(NamedKey::Enter) if mods.ctrl && !mods.shift && !mods.alt => {
                vscode_insert_line_below(buf, sel);
            }
            Key::Named(NamedKey::Enter) if mods.ctrl && mods.shift && !mods.alt => {
                vscode_insert_line_above(buf, sel);
            }
            Key::Char(']') if plain_ctrl => vscode_indent(buf, sel, ctx),
            Key::Char('[') if plain_ctrl => vscode_outdent(buf, sel, ctx),
            Key::Char('g') | Key::Char('G') if plain_ctrl => {
                return vec![Effect::HostCommand("goToLine".to_string(), Vec::new())];
            }
            Key::Char('/') if plain_ctrl => vscode_toggle_comment(buf, sel, ctx),
            Key::Char('k') | Key::Char('K') if plain_ctrl => {
                self.pending_ctrl_k = true;
            }
            Key::Named(NamedKey::Enter) if no_text_mods => vscode_enter(buf, sel, ctx),
            Key::Named(NamedKey::Tab) if no_text_mods && !shift => vscode_tab(buf, sel, ctx),
            Key::Named(NamedKey::Tab) if no_text_mods => vscode_outdent(buf, sel, ctx),
            Key::Named(NamedKey::BackTab) if no_text_mods => vscode_outdent(buf, sel, ctx),
            Key::Named(NamedKey::Backspace) if no_text_mods => {
                vscode_backspace(buf, sel);
            }
            Key::Named(NamedKey::Delete) if no_text_mods => {
                vscode_delete_forward(buf, sel);
            }
            Key::Char(c) if no_text_mods => {
                let mut encoded = [0u8; 4];
                insert_at_each_selection(buf, sel, c.encode_utf8(&mut encoded));
            }
            _ => self.mark_unhandled(),
        }
        if self.pending_ctrl_k {
            // Takes precedence over whatever the match above set: still
            // waiting on `Ctrl+K`'s second key always means `Pending`.
            self.last_outcome = KeyOutcome::Pending;
        }
        Vec::new()
    }

    /// `Up`/`Down`/`PageUp`/`PageDown`: moves every selection's `head` to
    /// the line `target` names for its current line (`None` leaves the
    /// head where it is — `Up` on the first line), at the column closest to
    /// that selection's goal column, extending with `shift` like
    /// [`move_or_extend`]. The goal is the one [`Self::goals`] recorded for
    /// this head, or the head's own visual column when the run starts
    /// here; either way it is recorded again for the next vertical motion.
    fn move_vertically<B: TextBuffer>(
        &mut self,
        buf: &B,
        sel: &mut Selections,
        ctx: &HostContext,
        shift: bool,
        target: impl Fn(usize) -> Option<usize>,
    ) {
        let reuse = self.goals.len() == sel.len();
        let previous = std::mem::take(&mut self.goals);
        let mut goals = Vec::with_capacity(sel.len());
        let mut index = 0;
        sel.map(|s| {
            let goal = previous
                .get(index)
                .filter(|(head, _)| reuse && *head == s.head)
                .map_or_else(|| visual_col(buf, s.head, ctx.tab_size), |(_, g)| *g);
            index += 1;
            let head = match target(s.head.line) {
                Some(line) if line != s.head.line => {
                    Pos::new(line, col_for_visual(buf, line, goal, ctx.tab_size))
                }
                _ => s.head,
            };
            goals.push((head, goal));
            if shift {
                Selection::new(s.anchor, head)
            } else {
                Selection::cursor(head)
            }
        });
        self.goals = goals;
    }

    /// Delivers clipboard text back to the engine after `Ctrl+V` requested
    /// it via [`Effect::ClipboardGet`] — the host's side of that effect's
    /// "delivered back ... out-of-band" contract, once the host actually
    /// has the clipboard contents (which may be async). Deletes each
    /// selection's own text first when it's non-empty, so the paste
    /// replaces it; a selection already collapsed to a cursor has nothing
    /// to delete, so `text` is simply inserted there.
    ///
    /// `linewise` mirrors [`Effect::ClipboardSet`]'s own flag: a linewise
    /// paste inserts `text` as whole line(s) above the (possibly now
    /// collapsed) cursor's line — VS Code's "Paste" with a whole-line copy
    /// on the clipboard — landing the cursor at the first pasted line's
    /// start. A charwise paste ordinarily inserts the whole of `text`
    /// inline at every cursor and advances each past it — except when
    /// `sel` holds more than one selection and splitting `text` on `\n`
    /// yields exactly that many pieces, which is VS Code's own "one clip
    /// per cursor" convention: that shape only arises from a multi-cursor
    /// `Ctrl+C`/`Ctrl+X` with the same cursor count (see [`vscode_copy`]),
    /// so each selection gets its own piece, in `sel`'s own order, rather
    /// than the whole joined text repeated at every one of them.
    ///
    /// A paste is never part of a typing burst: when one is still open
    /// (the `Ctrl+V` that requested the clipboard normally closes it
    /// already), the result starts with the [`Effect::UndoGroupEnd`] that
    /// closes it.
    pub fn paste<B: TextBuffer>(
        &mut self,
        text: &str,
        linewise: bool,
        buf: &mut B,
        sel: &mut Selections,
    ) -> Vec<Effect> {
        let effects = self.close_undo_group();
        if linewise {
            transform_each_selection_descending(buf, sel, |_buf, s| {
                let mut edits = Vec::new();
                let at = if s.is_cursor() {
                    s.head
                } else {
                    let range = s.range();
                    edits.push(Edit::delete(range));
                    range.start
                };
                let insert_at = Pos::new(at.line, 0);
                edits.push(Edit::insert(insert_at, text));
                (edits, Selection::cursor(insert_at))
            });
            return effects;
        }
        let pieces: Vec<&str> = text.split('\n').collect();
        let distribute = sel.len() > 1 && pieces.len() == sel.len();
        let mut next_piece = 0;
        transform_each_selection_descending(buf, sel, |_buf, s| {
            let piece = if distribute { pieces[next_piece] } else { text };
            next_piece += 1;
            let mut edits = Vec::new();
            let at = if s.is_cursor() {
                s.head
            } else {
                let range = s.range();
                edits.push(Edit::delete(range));
                range.start
            };
            edits.push(Edit::insert(at, piece));
            (edits, Selection::cursor(end_of_inserted(at, piece)))
        });
        effects
    }
}

/// Moves every selection in `sel` by applying `motion` to its `head`. With
/// `shift` extends the selection, keeping `anchor` where it was; without it
/// collapses to a cursor at the new `head`, discarding any prior `anchor`.
fn move_or_extend(sel: &mut Selections, shift: bool, motion: impl Fn(Pos) -> Pos) {
    sel.map(|s| {
        let head = motion(s.head);
        if shift {
            Selection::new(s.anchor, head)
        } else {
            Selection::cursor(head)
        }
    });
}

/// Which end of a non-empty selection a plain, unmodified horizontal arrow
/// collapses to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Edge {
    Start,
    End,
}

/// `Left`/`Right` with no `Ctrl` held: with `Shift` held, extends the
/// selection by applying `motion` to `head`, same as [`move_or_extend`]. Held
/// alone on a non-empty selection, collapses to that selection's `edge`
/// (start for `Left`, end for `Right`) without moving — the transition an
/// arrow key without `Shift` makes in VS Code, which dismisses the selection
/// onto the near edge the key points at rather than stepping past it. On an
/// already-collapsed cursor, falls back to applying `motion` to `head` like
/// any other unmodified motion.
fn move_or_collapse(sel: &mut Selections, shift: bool, edge: Edge, motion: impl Fn(Pos) -> Pos) {
    sel.map(|s| {
        if shift {
            let head = motion(s.head);
            Selection::new(s.anchor, head)
        } else if s.is_cursor() {
            Selection::cursor(motion(s.head))
        } else {
            let range = s.range();
            Selection::cursor(match edge {
                Edge::Start => range.start,
                Edge::End => range.end,
            })
        }
    });
}

/// `Ctrl+L` — "Select Line": grows `sel` to cover every full line it
/// currently touches (`anchor` at the first touched line's start, `head`
/// one line past the last touched line's start). Pressed again on a
/// selection that already starts and touches full lines this way, it grows
/// by one further line, so repeated presses walk down the buffer one line
/// at a time. On the buffer's last line (no further line to extend into),
/// it instead lands `head` on that line's own end, so repeats there are a
/// no-op rather than reaching past the buffer.
fn select_line<B: TextBuffer>(buf: &B, sel: Selection) -> Selection {
    let range = sel.range();
    let first_line = range.start.line;
    let touched_through = range.end.line + 1;
    let line_count = buf.line_count();
    let head = if touched_through < line_count {
        Pos::new(touched_through, 0)
    } else {
        let last = line_count.saturating_sub(1);
        Pos::new(last, buf.line_len(last))
    };
    Selection::new(Pos::new(first_line, 0), head)
}

/// `Left` — one character left, wrapping to the end of the previous line
/// at column 0 (no-op at the very start of the buffer).
fn move_char_left<B: TextBuffer>(buf: &B, pos: Pos) -> Pos {
    step_backward(buf, pos).unwrap_or(pos)
}

/// `Right` — one character right, wrapping to the start of the next line
/// at the end of a line (no-op at the very end of the buffer).
fn move_char_right<B: TextBuffer>(buf: &B, pos: Pos) -> Pos {
    step_forward(buf, pos).unwrap_or(pos)
}

/// `Up` with `Ctrl` held — one line up, clamping the column to the
/// destination line's length. No-op on the first line.
fn move_line_up<B: TextBuffer>(buf: &B, pos: Pos) -> Pos {
    match pos.line.checked_sub(1) {
        Some(line) => Pos::new(line, pos.col.min(buf.line_len(line))),
        None => pos,
    }
}

/// `Down` with `Ctrl` held — one line down, clamping the column to the
/// destination line's length. No-op on the last line.
fn move_line_down<B: TextBuffer>(buf: &B, pos: Pos) -> Pos {
    let next = pos.line + 1;
    if next < buf.line_count() {
        Pos::new(next, pos.col.min(buf.line_len(next)))
    } else {
        pos
    }
}

/// `End` — the end of the current line (one past its last character, the
/// landing column every other motion here also uses — this crate has no
/// Normal-mode-style "never past the last character" clamp).
fn line_end<B: TextBuffer>(buf: &B, pos: Pos) -> Pos {
    Pos::new(pos.line, buf.line_len(pos.line))
}

/// `Home` — VS Code's smart-Home: the line's first non-blank column, or
/// column 0 if the cursor is already there (or the line is all blank).
fn smart_home<B: TextBuffer>(buf: &B, pos: Pos) -> Pos {
    let line = buf.line(pos.line).unwrap_or_default();
    let first_non_blank = line.chars().take_while(char::is_ascii_whitespace).count();
    let col = if pos.col == first_non_blank {
        0
    } else {
        first_non_blank
    };
    Pos::new(pos.line, col)
}

/// `Ctrl+Home` — the very start of the buffer.
fn doc_start() -> Pos {
    Pos::new(0, 0)
}

/// `Ctrl+End` — the very end of the buffer (the end of its last line).
fn doc_end<B: TextBuffer>(buf: &B) -> Pos {
    let last = buf.line_count().saturating_sub(1);
    Pos::new(last, buf.line_len(last))
}

/// `PageUp` with `Ctrl` held — `ctx.viewport_rows` lines up, clamping
/// the column to the destination line's length.
fn page_up<B: TextBuffer>(buf: &B, ctx: &HostContext, pos: Pos) -> Pos {
    let line = pos.line.saturating_sub(ctx.viewport_rows);
    Pos::new(line, pos.col.min(buf.line_len(line)))
}

/// `PageDown` with `Ctrl` held — `ctx.viewport_rows` lines down, clamped
/// to the last line and with the column clamped to its length.
fn page_down<B: TextBuffer>(buf: &B, ctx: &HostContext, pos: Pos) -> Pos {
    let max_line = buf.line_count().saturating_sub(1);
    let line = (pos.line + ctx.viewport_rows).min(max_line);
    Pos::new(line, pos.col.min(buf.line_len(line)))
}

/// Steps `pos` one character forward, crossing into the next line at the
/// end of the current one. `None` at the very end of the buffer.
fn step_forward<B: TextBuffer>(buf: &B, pos: Pos) -> Option<Pos> {
    let line_len = buf.line_len(pos.line);
    if pos.col < line_len {
        Some(Pos::new(pos.line, pos.col + 1))
    } else if pos.line + 1 < buf.line_count() {
        Some(Pos::new(pos.line + 1, 0))
    } else {
        None
    }
}

/// Steps `pos` one character backward, crossing into the end of the
/// previous line at column 0. `None` at the very start of the buffer.
fn step_backward<B: TextBuffer>(buf: &B, pos: Pos) -> Option<Pos> {
    if pos.col > 0 {
        Some(Pos::new(pos.line, pos.col - 1))
    } else if pos.line > 0 {
        let prev = pos.line - 1;
        Some(Pos::new(prev, buf.line_len(prev)))
    } else {
        None
    }
}

/// The character class at `pos`, treating a position one past a line's
/// last character as [`CharClass::Blank`] (a virtual newline) as long as
/// there's a further line — i.e. `None` only at the very end of the
/// buffer, where there is no "next character" at all.
fn class_at<B: TextBuffer>(buf: &B, ctx: &HostContext, pos: Pos) -> Option<CharClass> {
    if let Some(c) = buf.char_at(pos) {
        Some(ctx.char_class(c))
    } else if pos.line + 1 < buf.line_count() {
        Some(CharClass::Blank)
    } else {
        None
    }
}

/// `Ctrl+Right` — the start of the next word: skips the rest of the
/// current word/separator run (if the cursor sits inside one), then skips
/// any blanks, landing on the first non-blank character after them (or at
/// the end of the buffer, if the current run reaches it first).
fn word_forward<B: TextBuffer>(buf: &B, ctx: &HostContext, pos: Pos) -> Pos {
    let mut cur = pos;
    let Some(class) = class_at(buf, ctx, cur) else {
        return cur;
    };
    if class != CharClass::Blank {
        loop {
            let Some(next) = step_forward(buf, cur) else {
                return cur;
            };
            if class_at(buf, ctx, next) == Some(class) {
                cur = next;
            } else {
                cur = next;
                break;
            }
        }
    }
    while class_at(buf, ctx, cur) == Some(CharClass::Blank) {
        match step_forward(buf, cur) {
            Some(next) => cur = next,
            None => break,
        }
    }
    cur
}

/// `Ctrl+Left` — the start of the previous (or current, if the cursor
/// isn't already at its start) word: skips any blanks backward, then skips
/// the rest of the word/separator run backward, landing on its first
/// character.
fn word_backward<B: TextBuffer>(buf: &B, ctx: &HostContext, pos: Pos) -> Pos {
    let Some(mut cur) = step_backward(buf, pos) else {
        return pos;
    };
    while matches!(class_at(buf, ctx, cur), Some(CharClass::Blank) | None) {
        match step_backward(buf, cur) {
            Some(prev) => cur = prev,
            None => return cur,
        }
    }
    let Some(class) = class_at(buf, ctx, cur) else {
        return cur;
    };
    while let Some(prev) = step_backward(buf, cur) {
        if class_at(buf, ctx, prev) == Some(class) {
            cur = prev;
        } else {
            break;
        }
    }
    cur
}

/// The `[start, end)` range of whole line `line`, including the newline
/// that follows it so deleting the range doesn't leave an empty line
/// behind — except on the buffer's last line, which has no following
/// newline to remove, so that range just spans the line's own content.
fn whole_line_range<B: TextBuffer>(buf: &B, line: usize) -> Range {
    whole_lines_range(buf, line, line)
}

/// The `[start, end)` range of every whole line from `start` through `end`
/// (inclusive), including the newline that follows the block — except when
/// `end` is the buffer's last line, which has no following newline to
/// remove, so that range just spans the block's own content.
fn whole_lines_range<B: TextBuffer>(buf: &B, start: usize, end: usize) -> Range {
    if end + 1 < buf.line_count() {
        Range::new(Pos::new(start, 0), Pos::new(end + 1, 0))
    } else {
        Range::new(Pos::new(start, 0), Pos::new(end, buf.line_len(end)))
    }
}

/// The inclusive `(first, last)` line indices selection `s` touches — the
/// VS Code line-shaping commands' (`Alt+Up`/`Down`, `Ctrl+Shift+K`,
/// `Ctrl+]`/`[`) notion of "the selected lines". A plain cursor touches
/// just its own line. A [`select_line`]-style selection whose `head` sits
/// at column `0` of the line past its last touched one (a whole-line
/// selection's own shape) doesn't touch that line — it's only there to
/// mark where the selection ends, not a line the selection covers.
fn selected_line_span(s: Selection) -> (usize, usize) {
    let range = s.range();
    let last = if range.end.col == 0 && range.end.line > range.start.line {
        range.end.line - 1
    } else {
        range.end.line
    };
    (range.start.line, last)
}

/// The text of every line from `start` through `end` (inclusive), joined
/// with `\n` and with no trailing `\n` of its own.
fn line_span_text<B: TextBuffer>(buf: &B, start: usize, end: usize) -> String {
    text_in_range(
        buf,
        Range::new(Pos::new(start, 0), Pos::new(end, buf.line_len(end))),
    )
}

/// Folds [`shift_after_edit`] over `edits` in order, landing `pos` where it
/// ends up once every one of them has been applied.
fn shift_through(pos: Pos, edits: &[Edit]) -> Pos {
    edits.iter().fold(pos, shift_after_edit)
}

/// The buffer's text within `range`, joining the lines it spans with `\n`.
fn text_in_range<B: TextBuffer>(buf: &B, range: Range) -> String {
    let Range { start, end } = range;
    if start.line == end.line {
        let line = buf.line(start.line).unwrap_or_default();
        return line
            .chars()
            .skip(start.col)
            .take(end.col - start.col)
            .collect();
    }
    let mut out: String = buf
        .line(start.line)
        .unwrap_or_default()
        .chars()
        .skip(start.col)
        .collect();
    for line in (start.line + 1)..end.line {
        out.push('\n');
        out.push_str(&buf.line(line).unwrap_or_default());
    }
    out.push('\n');
    out.extend(buf.line(end.line).unwrap_or_default().chars().take(end.col));
    out
}

/// The text `Ctrl+C`/`Ctrl+X` act on for selection `s`: its own text if
/// non-empty, or the whole line it's collapsed on (with a trailing `\n`,
/// VS Code's own "copy current line" convention) if it's a cursor —
/// alongside whether that text is linewise, and the range it came from.
fn clipboard_source<B: TextBuffer>(buf: &B, s: Selection) -> (String, bool, Range) {
    if s.is_cursor() {
        let line = s.head.line;
        let text = format!("{}\n", buf.line(line).unwrap_or_default());
        (text, true, whole_line_range(buf, line))
    } else {
        let range = s.range();
        (text_in_range(buf, range), false, range)
    }
}

/// Whether ranges `a` and `b` share any text, or are the same range —
/// two cursors on one line both resolve to that line's identical
/// [`whole_line_range`], which may be empty on an empty last line.
fn ranges_overlap_or_equal(a: Range, b: Range) -> bool {
    a == b || (a.start < b.end && b.start < a.end)
}

/// Every selection's [`clipboard_source`] piece, with pieces whose ranges
/// overlap (or coincide) folded into one covering their union, so text
/// that more than one selection targets appears once — the same text a
/// cut's merged deletion removes. Pieces keep the order their first
/// selection has in `sel`. Each is `(text, is_line)`; a folded piece is
/// linewise only if every piece folded into it was.
fn clipboard_pieces<B: TextBuffer>(buf: &B, sel: &Selections) -> Vec<(String, bool)> {
    let mut merged: Vec<(Range, bool, bool)> = Vec::with_capacity(sel.len());
    for s in sel.iter() {
        let (_, is_line, range) = clipboard_source(buf, *s);
        if let Some(m) = merged
            .iter_mut()
            .find(|(r, _, _)| ranges_overlap_or_equal(*r, range))
        {
            m.0 = Range::new(m.0.start.min(range.start), m.0.end.max(range.end));
            m.1 &= is_line;
            m.2 |= is_line;
        } else {
            merged.push((range, is_line, is_line));
        }
    }
    merged
        .into_iter()
        .map(|(range, all_line, any_line)| {
            let mut text = text_in_range(buf, range);
            // A whole-line piece always ends in `\n`, even on the last
            // line, whose range has no following newline to include.
            if any_line && !text.ends_with('\n') {
                text.push('\n');
            }
            (text, all_line)
        })
        .collect()
}

/// `Ctrl+C` — copies every selection's [`clipboard_source`] text (via
/// [`clipboard_pieces`], so text several selections share is copied once)
/// into one [`Effect::ClipboardSet`], joining pieces with `\n` unless every
/// one of them is a whole-line copy (each of which already carries its own
/// trailing `\n`, so those simply concatenate). `linewise` is set only when
/// every selection took the whole-line path — a multi-cursor copy with any
/// real selection among them is charwise as a whole, matching VS Code.
/// Reads the buffer only; moves nothing.
fn vscode_copy<B: TextBuffer>(buf: &B, sel: &Selections) -> Vec<Effect> {
    let pieces = clipboard_pieces(buf, sel);
    let linewise = pieces.iter().all(|(_, is_line)| *is_line);
    let texts: Vec<String> = pieces.into_iter().map(|(t, _)| t).collect();
    let text = texts.join(if linewise { "" } else { "\n" });
    vec![Effect::ClipboardSet { text, linewise }]
}

/// `Ctrl+X` — [`vscode_copy`]'s effect, then deletes every selection's
/// [`clipboard_source`] range, collapsing each to a cursor at its own
/// range's start.
fn vscode_cut<B: TextBuffer>(buf: &mut B, sel: &mut Selections) -> Vec<Effect> {
    let effects = vscode_copy(buf, sel);
    transform_each_selection_descending(buf, sel, |buf, s| {
        let (_, _, range) = clipboard_source(buf, s);
        (vec![Edit::delete(range)], Selection::cursor(range.start))
    });
    effects
}

/// Whether ranges `a` and `b` overlap, or merely touch (one's end sits
/// exactly at the other's start, with no gap between them).
fn ranges_touch_or_overlap(a: Range, b: Range) -> bool {
    a.start <= b.end && b.start <= a.end
}

/// Applies `op` to every selection in `sel` — computing, from the host's
/// pre-mutation `buf` and that selection's own original value, the
/// [`Edit`]s to apply and the resulting [`Selection`] — and carries out
/// those edits in descending order of position.
///
/// Every selection's own `(edits, result)` pair is computed up front
/// against that same unmutated `buf`, so a selection whose computed range
/// reaches back past a neighbouring selection — a whole line two cursors
/// both sit on, or a word two cursors both sit inside — still sees that
/// neighbour's own original text rather than whatever an earlier-applied
/// edit already left behind.
///
/// When that computed shape is a single [`Edit::Delete`] collapsing to its
/// own range's start — the shape every call site but [`EditEngine::paste`]
/// uses — any two such ranges that overlap or touch are merged
/// (transitively) into one deletion, so a line or word targeted by more
/// than one cursor is deleted exactly once and every cursor that targeted
/// it collapses to the same place. Any other shape (a paste's
/// delete-then-insert) is applied on its own, as computed, since it never
/// reaches past its own selection. Such solo items are assumed never to
/// overlap each other or a delete group; that is not checked.
///
/// Processing bottom of the buffer up means every edit lands entirely at
/// or after every operation still waiting its turn, so each of those still
/// finds its own original position untouched when its own turn comes. The
/// one thing descending order doesn't protect is a result already settled
/// by an *earlier* (so higher-positioned) turn: a later edit can still land
/// before it. [`shift_after_edit`] re-maps every already-settled result
/// across each such edit as it happens, so by the time every operation has
/// had its turn, every result reflects every edit made after it was
/// settled. Writes every result back by its original index, so `sel`'s own
/// order and primary index are unchanged.
fn transform_each_selection_descending<B: TextBuffer>(
    buf: &mut B,
    sel: &mut Selections,
    mut op: impl FnMut(&B, Selection) -> (Vec<Edit>, Selection),
) {
    let original = sel.as_slice().to_vec();
    let computed: Vec<(Vec<Edit>, Selection)> = original.iter().map(|s| op(buf, *s)).collect();

    struct DeleteGroup {
        indices: Vec<usize>,
        range: Range,
    }
    let mut groups: Vec<DeleteGroup> = Vec::new();
    let mut solo: Vec<usize> = Vec::new();
    for (idx, (edits, result)) in computed.iter().enumerate() {
        match edits.as_slice() {
            [Edit::Delete { range }] if *result == Selection::cursor(range.start) => {
                groups.push(DeleteGroup {
                    indices: vec![idx],
                    range: *range,
                });
            }
            _ => solo.push(idx),
        }
    }
    // Merge any two delete groups whose ranges overlap or touch,
    // transitively, until no further pair combines — a chain of adjacent
    // ranges (e.g. three cursors sharing one line) collapses to one span.
    loop {
        let mut merged_any = false;
        let mut i = 0;
        while i < groups.len() {
            let mut j = i + 1;
            while j < groups.len() {
                if ranges_touch_or_overlap(groups[i].range, groups[j].range) {
                    let other = groups.remove(j);
                    groups[i].range = Range::new(
                        groups[i].range.start.min(other.range.start),
                        groups[i].range.end.max(other.range.end),
                    );
                    groups[i].indices.extend(other.indices);
                    merged_any = true;
                } else {
                    j += 1;
                }
            }
            i += 1;
        }
        if !merged_any {
            break;
        }
    }

    enum Pending {
        Delete {
            indices: Vec<usize>,
            range: Range,
        },
        Solo {
            index: usize,
            edits: Vec<Edit>,
            result: Selection,
        },
    }
    let mut pending: Vec<Pending> = Vec::new();
    for g in groups {
        pending.push(Pending::Delete {
            indices: g.indices,
            range: g.range,
        });
    }
    for idx in solo {
        let (edits, result) = computed[idx].clone();
        pending.push(Pending::Solo {
            index: idx,
            edits,
            result,
        });
    }
    pending.sort_by(|a, b| {
        let start = |p: &Pending| match p {
            Pending::Delete { range, .. } => range.start,
            Pending::Solo { index, .. } => original[*index].range().start,
        };
        start(b).cmp(&start(a))
    });

    let mut results: Vec<Option<Selection>> = vec![None; original.len()];
    for item in pending {
        match item {
            Pending::Delete { indices, range } => {
                let edit = Edit::delete(range);
                for settled in results.iter_mut().flatten() {
                    *settled = Selection::new(
                        shift_after_edit(settled.anchor, &edit),
                        shift_after_edit(settled.head, &edit),
                    );
                }
                let applied = buf.apply(edit);
                debug_assert!(applied.is_ok(), "computed delete range must apply");
                let cursor = Selection::cursor(range.start);
                for idx in indices {
                    results[idx] = Some(cursor);
                }
            }
            Pending::Solo {
                index,
                edits,
                result,
            } => {
                for edit in edits {
                    for settled in results.iter_mut().flatten() {
                        *settled = Selection::new(
                            shift_after_edit(settled.anchor, &edit),
                            shift_after_edit(settled.head, &edit),
                        );
                    }
                    let applied = buf.apply(edit);
                    debug_assert!(applied.is_ok(), "computed edit must apply");
                }
                results[index] = Some(result);
            }
        }
    }

    let mut next = 0;
    sel.map(|_| {
        let result = results[next].take().expect("every selection was processed");
        next += 1;
        result
    });
}

/// Merges every selection's [`selected_line_span`] into disjoint blocks —
/// each a list of the original indices it covers plus the block's own
/// `(start, end)` line span — for a line-shaping command whose edits touch
/// every line a block spans, not just the one line a lone cursor sits on.
/// Two spans that share a line always merge, since a line two cursors
/// both touch can only be edited once. When `merge_adjacent` is set, two
/// spans on directly consecutive lines merge too: a command that swaps a
/// block with its neighbouring line (`Alt+Up`/`Down`) needs that neighbour
/// treated as part of one shared swap rather than each block's own,
/// conflicting swap with it. Returned blocks are sorted ascending by
/// `start`.
fn merge_line_blocks(sel: &Selections, merge_adjacent: bool) -> Vec<(Vec<usize>, usize, usize)> {
    let mut blocks: Vec<(Vec<usize>, usize, usize)> = sel
        .iter()
        .enumerate()
        .map(|(idx, s)| {
            let (start, end) = selected_line_span(*s);
            (vec![idx], start, end)
        })
        .collect();
    blocks.sort_by_key(|(_, start, _)| *start);
    loop {
        let mut merged_any = false;
        let mut i = 0;
        while i + 1 < blocks.len() {
            let touches = if merge_adjacent {
                blocks[i + 1].1 <= blocks[i].2 + 1
            } else {
                blocks[i + 1].1 <= blocks[i].2
            };
            if touches {
                let next = blocks.remove(i + 1);
                blocks[i].0.extend(next.0);
                blocks[i].2 = blocks[i].2.max(next.2);
                merged_any = true;
            } else {
                i += 1;
            }
        }
        if !merged_any {
            break;
        }
    }
    blocks
}

/// Runs `op` once per [`merge_line_blocks`] block rather than once per
/// selection — the shape every VS Code line-shaping command
/// (`Alt+Up`/`Down`, `Shift+Alt+Up`/`Down`, `Ctrl+]`/`[`) needs, since each
/// works on whole lines and two cursors routinely share or neighbour one
/// (`Ctrl+D`, `Alt+click`, two `Alt+Up` presses in a row). Computing each
/// selection's edits independently against the unmutated buffer the way
/// [`transform_each_selection_descending`] does would recompute the same
/// line's edit twice, or two neighbouring blocks' conflicting swaps with
/// the same line; grouping first and running `op` once per block avoids
/// both.
///
/// `op` receives the buffer and the block's own `(start, end)` line span
/// and returns its `Edit`s together with the function that places any
/// position of its own once those edits land. That is ordinarily
/// [`shift_through`] over the same edits, but a command whose edits aren't
/// unambiguous at every position within the block — an insert landing
/// exactly where a selection already sits, which [`shift_after_edit`]'s
/// generic "anything at or after this point moves forward" rule resolves
/// the wrong way when the selection is meant to stay with what's *before*
/// the inserted text — supplies its own.
fn transform_line_blocks<B: TextBuffer>(
    buf: &mut B,
    sel: &mut Selections,
    merge_adjacent: bool,
    mut op: impl FnMut(&B, usize, usize) -> (Vec<Edit>, Box<dyn Fn(Pos) -> Pos>),
) {
    let original = sel.as_slice().to_vec();
    let mut blocks = merge_line_blocks(sel, merge_adjacent);
    // Bottom of the buffer up, so a block's own edits never move a block
    // whose turn hasn't come yet.
    blocks.sort_by_key(|(_, start, _)| std::cmp::Reverse(*start));

    let mut results: Vec<Option<Selection>> = vec![None; original.len()];
    for (indices, start, end) in blocks {
        let (edits, remap) = op(buf, start, end);
        for settled in results.iter_mut().flatten() {
            for edit in &edits {
                *settled = Selection::new(
                    shift_after_edit(settled.anchor, edit),
                    shift_after_edit(settled.head, edit),
                );
            }
        }
        for edit in edits {
            let applied = buf.apply(edit);
            debug_assert!(applied.is_ok(), "computed edit must apply");
        }
        for idx in indices {
            let s = original[idx];
            results[idx] = Some(Selection::new(remap(s.anchor), remap(s.head)));
        }
    }

    let mut next = 0;
    sel.map(|_| {
        let result = results[next].take().expect("every selection was processed");
        next += 1;
        result
    });
}

/// Where `pos` lands once `edit` is applied to the buffer it names a
/// position in: unchanged if `pos` is before `edit`'s own span; collapsed
/// to a [`Edit::Delete`]'s own `range.start` if `pos` fell inside the
/// deleted span; shifted by however many lines/columns `edit` added or
/// removed otherwise. `Edit` is `#[non_exhaustive]`; a future variant
/// leaves `pos` untouched rather than failing to compile.
fn shift_after_edit(pos: Pos, edit: &Edit) -> Pos {
    match edit {
        Edit::Insert { pos: at, text } => {
            if pos < *at {
                return pos;
            }
            let mut lines = text.split('\n');
            let first_len = lines.next().map_or(0, |l| l.chars().count());
            let rest: Vec<&str> = lines.collect();
            if pos.line != at.line {
                return Pos::new(pos.line + rest.len(), pos.col);
            }
            match rest.last() {
                None => Pos::new(pos.line, pos.col + first_len),
                Some(last) => Pos::new(
                    pos.line + rest.len(),
                    last.chars().count() + (pos.col - at.col),
                ),
            }
        }
        Edit::Delete { range } => {
            let Range { start, end } = *range;
            if pos <= start {
                pos
            } else if pos < end {
                start
            } else if pos.line == end.line {
                Pos::new(
                    pos.line - (end.line - start.line),
                    start.col + (pos.col - end.col),
                )
            } else {
                Pos::new(pos.line - (end.line - start.line), pos.col)
            }
        }
        _ => pos,
    }
}

/// `Ctrl+Delete` — deletes the selection if non-empty, or from the cursor
/// to [`word_forward`]'s landing position otherwise, reusing the same
/// word-boundary classification `Ctrl+Right` uses rather than a separate
/// word-delete grammar.
fn delete_word_forward<B: TextBuffer>(buf: &mut B, ctx: &HostContext, sel: &mut Selections) {
    transform_each_selection_descending(buf, sel, |buf, s| {
        let range = if s.is_cursor() {
            Range::new(s.head, word_forward(buf, ctx, s.head))
        } else {
            s.range()
        };
        (vec![Edit::delete(range)], Selection::cursor(range.start))
    });
}

/// `Ctrl+Backspace` — deletes the selection if non-empty, or from
/// [`word_backward`]'s landing position to the cursor otherwise, reusing
/// the same word-boundary classification `Ctrl+Left` uses.
fn delete_word_backward<B: TextBuffer>(buf: &mut B, ctx: &HostContext, sel: &mut Selections) {
    transform_each_selection_descending(buf, sel, |buf, s| {
        let range = if s.is_cursor() {
            Range::new(word_backward(buf, ctx, s.head), s.head)
        } else {
            s.range()
        };
        (vec![Edit::delete(range)], Selection::cursor(range.start))
    });
}

/// The cursor position after inserting `text` at `pos` — the same
/// "advance past what was just pasted" landing [`shift_after_edit`] gives
/// any other position behind `pos` for the same insert.
fn end_of_inserted(pos: Pos, text: &str) -> Pos {
    shift_after_edit(pos, &Edit::insert(pos, text))
}

// ── Typing ───────────────────────────────────────────────────────────────

/// A plain typed character, `Enter`, or any other single piece of literal
/// `text` a host hands straight to the buffer: replaces every selection's
/// own non-empty span with `text` (a cursor has nothing to replace), then
/// lands that selection's cursor just past what was inserted. The same
/// shape every cursor gets, independently — typing with several cursors
/// active is exactly this, run once per selection via
/// [`transform_each_selection_descending`], which is what keeps two
/// cursors sharing no text from ever seeing each other's edit.
fn insert_at_each_selection<B: TextBuffer>(buf: &mut B, sel: &mut Selections, text: &str) {
    transform_each_selection_descending(buf, sel, |_buf, s| {
        let mut edits = Vec::new();
        let at = if s.is_cursor() {
            s.head
        } else {
            let range = s.range();
            edits.push(Edit::delete(range));
            range.start
        };
        edits.push(Edit::insert(at, text));
        (edits, Selection::cursor(end_of_inserted(at, text)))
    });
}

/// `Backspace` — deletes the selection if non-empty, or the one character
/// behind the cursor otherwise (a no-op at the very start of the buffer).
fn vscode_backspace<B: TextBuffer>(buf: &mut B, sel: &mut Selections) {
    transform_each_selection_descending(buf, sel, |buf, s| {
        let range = if s.is_cursor() {
            let start = step_backward(buf, s.head).unwrap_or(s.head);
            Range::new(start, s.head)
        } else {
            s.range()
        };
        (vec![Edit::delete(range)], Selection::cursor(range.start))
    });
}

/// `Delete` — deletes the selection if non-empty, or the one character
/// ahead of the cursor otherwise (a no-op at the very end of the buffer).
fn vscode_delete_forward<B: TextBuffer>(buf: &mut B, sel: &mut Selections) {
    transform_each_selection_descending(buf, sel, |buf, s| {
        let range = if s.is_cursor() {
            let end = step_forward(buf, s.head).unwrap_or(s.head);
            Range::new(s.head, end)
        } else {
            s.range()
        };
        (vec![Edit::delete(range)], Selection::cursor(range.start))
    });
}

// ── Multi-cursor ─────────────────────────────────────────────────────────

/// Replaces the selection at `index` in place — every other selection,
/// and which index is primary, is unchanged. [`Selections`] has no direct
/// "set this one" accessor, only [`Selections::map`] (every selection) and
/// [`Selections::push`]/[`Selections::set_primary`] (add one, retarget
/// primary); this is the one place that needs to replace a single
/// existing selection without touching the rest — `Ctrl+D`'s first press,
/// which turns the primary cursor into a word selection rather than
/// adding a second selection next to it.
fn replace_selection_at(sel: &mut Selections, index: usize, replacement: Selection) {
    let mut i = 0;
    sel.map(|s| {
        let out = if i == index { replacement } else { s };
        i += 1;
        out
    });
}

/// The `[start, end)` span of the word-class run at `pos` — the same
/// character class [`word_forward`]/[`word_backward`] walk, read via
/// [`class_at`] so `pos` one past the buffer's last character (which
/// names no character) correctly yields `None` rather than a bogus
/// zero-width word. `None` when `pos` doesn't sit on a word character at
/// all (blank or separator) — `Ctrl+D`'s own "nothing to select" case.
fn word_range_at<B: TextBuffer>(buf: &B, ctx: &HostContext, pos: Pos) -> Option<Range> {
    if class_at(buf, ctx, pos) != Some(CharClass::Word) {
        return None;
    }
    let mut start = pos;
    while let Some(prev) = step_backward(buf, start) {
        if class_at(buf, ctx, prev) == Some(CharClass::Word) {
            start = prev;
        } else {
            break;
        }
    }
    let mut end = pos;
    while class_at(buf, ctx, end) == Some(CharClass::Word) {
        match step_forward(buf, end) {
            Some(next) => end = next,
            None => break,
        }
    }
    Some(Range::new(start, end))
}

/// The next occurrence of literal `text` starting at or after `after` —
/// `Ctrl+D`'s own "add next occurrence" search. When `wrap` is `true`
/// (`Ctrl+D`'s case), reaching the end of the buffer wraps around to its
/// start rather than stopping. When `wrap` is `false`
/// (`Ctrl+Shift+L`'s "every occurrence" case, which scans the whole buffer
/// in one forward pass from its start and must not revisit a position),
/// reaching the end terminates the search. Case-sensitive, and never
/// matches an empty `text`. Bounded by the buffer's own total length, so a
/// `text` found nowhere (or `after` already past every position)
/// terminates rather than looping forever.
fn find_next_occurrence<B: TextBuffer>(
    buf: &B,
    text: &str,
    after: Pos,
    wrap: bool,
) -> Option<Range> {
    let want_len = text.chars().count();
    if want_len == 0 {
        return None;
    }
    let total_positions = buf.text().chars().count() + 1;
    let mut cur = after;
    for _ in 0..total_positions {
        if let Some(end) = advance_chars(buf, cur, want_len) {
            if text_in_range(buf, Range::new(cur, end)) == text {
                return Some(Range::new(cur, end));
            }
        }
        cur = match step_forward(buf, cur) {
            Some(next) => next,
            None if wrap => doc_start(),
            None => return None,
        };
    }
    None
}

/// Steps `pos` forward `n` characters, or `None` if the buffer ends first.
fn advance_chars<B: TextBuffer>(buf: &B, pos: Pos, n: usize) -> Option<Pos> {
    let mut cur = pos;
    for _ in 0..n {
        cur = step_forward(buf, cur)?;
    }
    Some(cur)
}

/// `Ctrl+D` — VS Code's "Add Selection To Next Find Match". The first
/// press, with the primary selection collapsed to a cursor on a word,
/// turns it into a selection of that whole word via [`word_range_at`].
/// Every press after that searches for [`find_next_occurrence`] of the
/// primary selection's own text, starting after the primary selection
/// itself — the most recently added one — and adds the match as a new
/// extra selection that becomes primary in turn, so a run of `Ctrl+D`
/// presses walks forward through the buffer, each press's find starting
/// where the previous press's own match ended (not where some other,
/// already-wrapped selection happens to end). A no-op once no further
/// (distinct) occurrence exists.
fn vscode_ctrl_d<B: TextBuffer>(buf: &B, ctx: &HostContext, sel: &mut Selections) {
    let primary = *sel.primary();
    if primary.is_cursor() {
        if let Some(word) = word_range_at(buf, ctx, primary.head) {
            replace_selection_at(
                sel,
                sel.primary_index(),
                Selection::new(word.start, word.end),
            );
        }
        return;
    }
    let text = text_in_range(buf, primary.range());
    if text.is_empty() {
        return;
    }
    let search_after = primary.range().end;
    let Some(found) = find_next_occurrence(buf, &text, search_after, true) else {
        return;
    };
    if sel.iter().any(|s| s.range() == found) {
        return;
    }
    let idx = sel.push(Selection::new(found.start, found.end));
    sel.set_primary(idx);
}

/// `Ctrl+Shift+L` — VS Code's "Select All Occurrences of Find Match":
/// selects the word under the primary cursor (or, if it's already a
/// selection, its own text), then adds one extra selection per further
/// occurrence in the buffer, in document order. The original
/// word/selection stays primary. A no-op when there's no word/selection
/// to search for.
///
/// Scans the buffer exactly once, forward from its start with no
/// wrapping, collecting every non-overlapping occurrence as it goes.
/// Overlapping occurrences (e.g. selecting one `a` out of `"aaa"`) never
/// land the scan back on `target` by equality, so a wrapping, "stop when
/// we see `target` again" search can run forever; a single non-wrapping
/// pass has nothing to wrap back onto and always terminates.
fn vscode_select_all_occurrences<B: TextBuffer>(buf: &B, ctx: &HostContext, sel: &mut Selections) {
    let primary = *sel.primary();
    let target = if primary.is_cursor() {
        match word_range_at(buf, ctx, primary.head) {
            Some(range) => range,
            None => return,
        }
    } else {
        primary.range()
    };
    let text = text_in_range(buf, target);
    if text.is_empty() {
        return;
    }
    let mut ranges = Vec::new();
    let mut cur = doc_start();
    while let Some(found) = find_next_occurrence(buf, &text, cur, false) {
        ranges.push(found);
        cur = found.end;
    }
    *sel = Selections::single(Selection::new(target.start, target.end));
    for range in ranges {
        if range == target {
            continue;
        }
        sel.push(Selection::new(range.start, range.end));
    }
}

/// `Ctrl+Alt+Up` — adds an extra cursor one line above the topmost cursor
/// already in `sel`, at the same column as the primary (clamped to that
/// line's own length), which becomes primary. A no-op already at line
/// `0`, or when a cursor is already there.
fn vscode_add_cursor_above<B: TextBuffer>(buf: &B, sel: &mut Selections) {
    let col = sel.primary().head.col;
    let min_line = sel.iter().map(|s| s.head.line).min().unwrap_or(0);
    let Some(line) = min_line.checked_sub(1) else {
        return;
    };
    let pos = Pos::new(line, col.min(buf.line_len(line)));
    if sel.iter().any(|s| *s == Selection::cursor(pos)) {
        return;
    }
    let idx = sel.push(Selection::cursor(pos));
    sel.set_primary(idx);
}

/// `Ctrl+Alt+Down` — adds an extra cursor one line below the bottommost
/// cursor already in `sel`, at the same column as the primary (clamped to
/// that line's own length), which becomes primary. A no-op already on the
/// buffer's last line, or when a cursor is already there.
fn vscode_add_cursor_below<B: TextBuffer>(buf: &B, sel: &mut Selections) {
    let col = sel.primary().head.col;
    let max_line = sel.iter().map(|s| s.head.line).max().unwrap_or(0);
    let last_line = buf.line_count().saturating_sub(1);
    if max_line >= last_line {
        return;
    }
    let line = max_line + 1;
    let pos = Pos::new(line, col.min(buf.line_len(line)));
    if sel.iter().any(|s| *s == Selection::cursor(pos)) {
        return;
    }
    let idx = sel.push(Selection::cursor(pos));
    sel.set_primary(idx);
}

/// `Alt+Up` — moves every merged block of touched lines up by one,
/// swapping places with the line directly above it (two blocks on
/// consecutive lines merge into one shared swap via
/// [`transform_line_blocks`]'s `merge_adjacent`, matching VS Code's own
/// "the whole run moves together" behaviour rather than each block
/// swapping with the same neighbour independently). A no-op for a block
/// that already starts at line `0`. Every selection within the block
/// follows its own text up with it, landing one line higher with its
/// columns unchanged.
fn vscode_move_lines_up<B: TextBuffer>(buf: &mut B, sel: &mut Selections) {
    transform_line_blocks(buf, sel, true, |buf, start, end| {
        if start == 0 {
            return (Vec::new(), Box::new(|pos| pos));
        }
        let above = start - 1;
        let above_text = buf.line(above).unwrap_or_default().to_string();
        if end + 1 < buf.line_count() {
            let edits = vec![
                Edit::delete(whole_line_range(buf, above)),
                Edit::insert(Pos::new(end, 0), format!("{above_text}\n")),
            ];
            let remap_edits = edits.clone();
            (
                edits,
                Box::new(move |pos: Pos| shift_through(pos, &remap_edits))
                    as Box<dyn Fn(Pos) -> Pos>,
            )
        } else {
            // The block already reaches the buffer's last line, which has
            // no line below it to insert `above_text` at the start of.
            // Appending it after the block's own last character instead
            // would land an insert exactly where a selection ending there
            // already sits — a position `shift_after_edit`'s generic
            // "at or after this point moves forward" rule pushes past the
            // appended text, when it should stay with the block's own
            // content. Replacing the whole above-plus-block span in one
            // edit and remapping each position by its own line offset
            // sidesteps that ambiguity entirely.
            let block_text = line_span_text(buf, start, end);
            let edits = vec![
                Edit::delete(Range::new(
                    Pos::new(above, 0),
                    Pos::new(end, buf.line_len(end)),
                )),
                Edit::insert(Pos::new(above, 0), format!("{block_text}\n{above_text}")),
            ];
            (
                edits,
                Box::new(move |pos: Pos| {
                    if pos.line >= start && pos.line <= end {
                        Pos::new(pos.line - 1, pos.col)
                    } else {
                        pos
                    }
                }) as Box<dyn Fn(Pos) -> Pos>,
            )
        }
    });
}

/// `Alt+Down` — the mirror of [`vscode_move_lines_up`]: moves every merged
/// block of touched lines down by one, swapping places with the line
/// directly below it. A no-op for a block that already ends on the
/// buffer's last line.
fn vscode_move_lines_down<B: TextBuffer>(buf: &mut B, sel: &mut Selections) {
    transform_line_blocks(buf, sel, true, |buf, start, end| {
        let below = end + 1;
        if below >= buf.line_count() {
            return (Vec::new(), Box::new(|pos| pos));
        }
        let below_text = buf.line(below).unwrap_or_default().to_string();
        let delete_range = if below + 1 >= buf.line_count() {
            // `below` is the buffer's last line: `whole_line_range` would
            // only empty it (it has no trailing newline of its own to
            // remove), leaving a stray blank line behind once the block
            // lands below it. Deleting from the end of the block's own
            // last line through the end of `below`'s content removes the
            // separator between them along with `below`, merging cleanly.
            Range::new(
                Pos::new(end, buf.line_len(end)),
                Pos::new(below, buf.line_len(below)),
            )
        } else {
            whole_line_range(buf, below)
        };
        let edits = vec![
            Edit::delete(delete_range),
            Edit::insert(Pos::new(start, 0), format!("{below_text}\n")),
        ];
        let remap_edits = edits.clone();
        (
            edits,
            Box::new(move |pos: Pos| shift_through(pos, &remap_edits)) as Box<dyn Fn(Pos) -> Pos>,
        )
    });
}

/// `Shift+Alt+Up` — duplicates every merged block of touched lines
/// directly above itself. Every selection within the block stays at the
/// same line indices, which the new upper copy now occupies (the original
/// shifts down) — VS Code's own "the duplicate becomes the thing you're
/// editing" feel, letting repeated presses keep stacking copies upward.
fn vscode_copy_lines_up<B: TextBuffer>(buf: &mut B, sel: &mut Selections) {
    transform_line_blocks(buf, sel, false, |buf, start, end| {
        let text = line_span_text(buf, start, end);
        let edits = vec![Edit::insert(Pos::new(start, 0), format!("{text}\n"))];
        (edits, Box::new(|pos: Pos| pos) as Box<dyn Fn(Pos) -> Pos>)
    });
}

/// `Shift+Alt+Down` — duplicates every merged block of touched lines
/// directly below itself. Every selection within the block moves down by
/// the block's own line count, onto the new copy — mirroring
/// [`vscode_copy_lines_up`]'s "follow the duplicate" behaviour.
fn vscode_copy_lines_down<B: TextBuffer>(buf: &mut B, sel: &mut Selections) {
    transform_line_blocks(buf, sel, false, |buf, start, end| {
        let text = line_span_text(buf, start, end);
        let edits = vec![Edit::insert(
            Pos::new(end, buf.line_len(end)),
            format!("\n{text}"),
        )];
        let shift = end - start + 1;
        (
            edits,
            Box::new(move |pos: Pos| Pos::new(pos.line + shift, pos.col))
                as Box<dyn Fn(Pos) -> Pos>,
        )
    });
}

/// `Ctrl+Shift+K` — deletes every line every selection touches outright.
/// Shares [`whole_lines_range`]'s "collapse to the deleted range's start"
/// shape with [`vscode_cut`], so [`transform_each_selection_descending`]
/// merges two selections that touch the same or adjacent lines into one
/// deletion rather than deleting past where either cursor landed.
fn vscode_delete_lines<B: TextBuffer>(buf: &mut B, sel: &mut Selections) {
    transform_each_selection_descending(buf, sel, |buf, s| {
        let (start, end) = selected_line_span(s);
        let range = whole_lines_range(buf, start, end);
        (vec![Edit::delete(range)], Selection::cursor(range.start))
    });
}

/// `Ctrl+Enter` — inserts a blank line below each selection's own `head`
/// line, ignoring the rest of its span (VS Code's own behaviour: this
/// command cares only about the cursor, not what's selected), and moves
/// the cursor onto that new blank line — VS Code's `insertLineAfter`
/// leaves you ready to type the new line, not back on the original text.
fn vscode_insert_line_below<B: TextBuffer>(buf: &mut B, sel: &mut Selections) {
    transform_each_selection_descending(buf, sel, |buf, s| {
        let line = s.head.line;
        let edits = if line + 1 < buf.line_count() {
            vec![Edit::insert(Pos::new(line + 1, 0), "\n")]
        } else {
            vec![Edit::insert(Pos::new(line, buf.line_len(line)), "\n")]
        };
        let cursor = Pos::new(line + 1, 0);
        (edits, Selection::cursor(cursor))
    });
}

/// `Ctrl+Shift+Enter` — inserts a blank line above each selection's own
/// `head` line, same "ignores the rest of the span" behaviour as
/// [`vscode_insert_line_below`], and moves the cursor onto that new blank
/// line — VS Code's `insertLineBefore` leaves you ready to type the new
/// line, not pushed down onto the original text.
fn vscode_insert_line_above<B: TextBuffer>(buf: &mut B, sel: &mut Selections) {
    transform_each_selection_descending(buf, sel, |_buf, s| {
        let line = s.head.line;
        let edits = vec![Edit::insert(Pos::new(line, 0), "\n")];
        (edits, Selection::cursor(Pos::new(line, 0)))
    });
}

/// How many leading characters `Ctrl+[` removes from `line`: one `\t` if
/// the line starts with one (regardless of [`HostContext::insert_spaces`]
/// — a tab-indented line dedents the same way either way), else up to
/// [`HostContext::indent_size`] leading spaces, however many of them are
/// actually there, else `0`.
fn dedent_width<B: TextBuffer>(buf: &B, line: usize, ctx: &HostContext) -> usize {
    let text = buf.line(line).unwrap_or_default();
    if text.starts_with('\t') {
        1
    } else {
        text.chars()
            .take(ctx.indent_size)
            .take_while(|&c| c == ' ')
            .count()
    }
}

/// The number of leading whitespace characters on `line`.
fn first_non_blank_col<B: TextBuffer>(buf: &B, line: usize) -> usize {
    buf.line(line)
        .unwrap_or_default()
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .count()
}

/// The visual column `pos` sits at: its char column, with every `\t`
/// before it advancing to the next multiple of `tab_size`.
fn visual_col<B: TextBuffer>(buf: &B, pos: Pos, tab_size: usize) -> usize {
    let tab_size = tab_size.max(1);
    buf.line(pos.line)
        .unwrap_or_default()
        .chars()
        .take(pos.col)
        .fold(0, |vcol, c| {
            if c == '\t' {
                (vcol / tab_size + 1) * tab_size
            } else {
                vcol + 1
            }
        })
}

/// The char column on `line` whose [`visual_col`] is closest to `goal`
/// (the earlier one on a tie, which only a `\t` spanning `goal` produces),
/// or the line's end when `goal` lies past it.
fn col_for_visual<B: TextBuffer>(buf: &B, line: usize, goal: usize, tab_size: usize) -> usize {
    let tab_size = tab_size.max(1);
    let mut vcol = 0;
    let text = buf.line(line).unwrap_or_default();
    for (col, c) in text.chars().enumerate() {
        let next = if c == '\t' {
            (vcol / tab_size + 1) * tab_size
        } else {
            vcol + 1
        };
        if next > goal {
            return if next - goal < goal - vcol {
                col + 1
            } else {
                col
            };
        }
        vcol = next;
    }
    text.chars().count()
}

/// The text `Ctrl+]`/`Tab` adds to the start of a line indented
/// `indent_width` visual columns: with [`HostContext::insert_spaces`], the
/// spaces that bring it to the next [`HostContext::indent_size`] stop (a
/// line indented off the grid lands back on it), otherwise one `\t`.
fn indent_step(ctx: &HostContext, indent_width: usize) -> String {
    if ctx.insert_spaces {
        let size = ctx.indent_size.max(1);
        " ".repeat(size - indent_width % size)
    } else {
        "\t".to_string()
    }
}

/// `Ctrl+]` (and `Tab` over a multi-line selection) — indents every line
/// every merged block of selections touches by [`indent_step`], shifting
/// every selection's own columns on an affected line right by its width.
/// Two selections sharing a line merge into one block via
/// [`transform_line_blocks`], so that line is indented once no matter how
/// many cursors sit on it.
///
/// Two rules of VS Code's `ShiftCommand` apply: an empty line inside a
/// block spanning several lines is left empty rather than given trailing
/// whitespace, and a non-empty selection that starts at or before its first
/// line's first non-blank column keeps that start where it is, so a
/// whole-line selection doesn't creep right on every press.
fn vscode_indent<B: TextBuffer>(buf: &mut B, sel: &mut Selections, ctx: &HostContext) {
    let staying_starts: Vec<Pos> = sel
        .iter()
        .filter(|s| !s.is_cursor())
        .map(|s| s.range().start)
        .filter(|start| start.col <= first_non_blank_col(buf, start.line))
        .collect();
    transform_line_blocks(buf, sel, false, |buf, start, end| {
        let edits: Vec<Edit> = (start..=end)
            .filter(|&line| start == end || buf.line_len(line) > 0)
            .map(|line| {
                let indent = Pos::new(line, first_non_blank_col(buf, line));
                let width = visual_col(buf, indent, ctx.tab_size);
                Edit::insert(Pos::new(line, 0), indent_step(ctx, width))
            })
            .collect();
        let remap_edits = edits.clone();
        let staying = staying_starts.clone();
        (
            edits,
            Box::new(move |pos: Pos| {
                if staying.contains(&pos) {
                    pos
                } else {
                    shift_through(pos, &remap_edits)
                }
            }) as Box<dyn Fn(Pos) -> Pos>,
        )
    });
}

/// `Tab` — when any selection spans more than one line or covers one
/// whole line, indents every touched line via [`vscode_indent`]. Otherwise
/// replaces every selection (a cursor has nothing to replace) with the
/// spaces that reach the next [`HostContext::indent_size`] stop from the
/// selection's start visual column, or a `\t` when
/// [`HostContext::insert_spaces`] is `false`, and lands each cursor after
/// it.
fn vscode_tab<B: TextBuffer>(buf: &mut B, sel: &mut Selections, ctx: &HostContext) {
    let indents_lines = sel.iter().any(|s| {
        let range = s.range();
        range.start.line != range.end.line
            || (!s.is_cursor()
                && range.start.col == 0
                && range.end.col == buf.line_len(range.end.line))
    });
    if indents_lines {
        vscode_indent(buf, sel, ctx);
        return;
    }
    transform_each_selection_descending(buf, sel, |buf, s| {
        let range = s.range();
        let text = indent_step(ctx, visual_col(buf, range.start, ctx.tab_size));
        let mut edits = Vec::new();
        if !s.is_cursor() {
            edits.push(Edit::delete(range));
        }
        let cursor = end_of_inserted(range.start, &text);
        edits.push(Edit::insert(range.start, text));
        (edits, Selection::cursor(cursor))
    });
}

/// `indent` with one level removed from its end: a trailing `\t`, or up to
/// [`HostContext::indent_size`] trailing spaces.
fn outdented(indent: &str, ctx: &HostContext) -> String {
    if let Some(rest) = indent.strip_suffix('\t') {
        return rest.to_string();
    }
    let spaces = indent
        .chars()
        .rev()
        .take(ctx.indent_size)
        .take_while(|c| *c == ' ')
        .count();
    indent[..indent.len() - spaces].to_string()
}

/// The built-in `Enter` rule: [`IndentAction::IndentOutdent`] between an
/// opening bracket and its own closer (`{|}`), [`IndentAction::Indent`]
/// after a line ending in `(`, `[` or `{`, else [`IndentAction::None`].
fn bracket_enter_action(before: &str, after: &str) -> IndentAction {
    let closer = match before.trim_end().chars().last() {
        Some('(') => ')',
        Some('[') => ']',
        Some('{') => '}',
        _ => return IndentAction::None,
    };
    if after.trim_start().starts_with(closer) {
        IndentAction::IndentOutdent
    } else {
        IndentAction::Indent
    }
}

/// `Enter` — replaces every selection with a line break, starting the new
/// line with the current line's indentation (only as much of it as lies
/// before the cursor), adjusted by the [`IndentAction`] that
/// [`HostContext::enter_rule`] returns or, when it returns `None` or is
/// unset, by [`bracket_enter_action`]. Each cursor lands at the end of the
/// new indentation.
fn vscode_enter<B: TextBuffer>(buf: &mut B, sel: &mut Selections, ctx: &HostContext) {
    transform_each_selection_descending(buf, sel, |buf, s| {
        let range = s.range();
        let start_line = buf.line(range.start.line).unwrap_or_default();
        let before: String = start_line.chars().take(range.start.col).collect();
        let after: String = buf
            .line(range.end.line)
            .unwrap_or_default()
            .chars()
            .skip(range.end.col)
            .collect();
        let indent: String = before
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let cx = EnterContext {
            language_id: &ctx.language_id,
            before: &before,
            after: &after,
        };
        let action = ctx
            .enter_rule
            .as_ref()
            .and_then(|rule| rule.apply(&cx))
            .unwrap_or_else(|| bracket_enter_action(&before, &after));
        let deeper = || {
            let indent_end = Pos::new(range.start.line, indent.chars().count());
            let width = visual_col(buf, indent_end, ctx.tab_size);
            format!("{indent}{}", indent_step(ctx, width))
        };
        let (new_indent, tail) = match action {
            IndentAction::Indent => (deeper(), String::new()),
            IndentAction::IndentOutdent => (deeper(), format!("\n{indent}")),
            IndentAction::Outdent => (outdented(&indent, ctx), String::new()),
            _ => (indent.clone(), String::new()),
        };
        let cursor = Pos::new(range.start.line + 1, new_indent.chars().count());
        let mut edits = Vec::new();
        if !s.is_cursor() {
            edits.push(Edit::delete(range));
        }
        edits.push(Edit::insert(range.start, format!("\n{new_indent}{tail}")));
        (edits, Selection::cursor(cursor))
    });
}

/// `Ctrl+[` — outdents every line every merged block of selections touches
/// by [`dedent_width`], skipping a line with no leading indentation to
/// remove rather than deleting text that isn't there. Shares
/// [`vscode_indent`]'s block-merging, so a line two cursors share is
/// outdented once.
fn vscode_outdent<B: TextBuffer>(buf: &mut B, sel: &mut Selections, ctx: &HostContext) {
    transform_line_blocks(buf, sel, false, |buf, start, end| {
        let edits: Vec<Edit> = (start..=end)
            .filter_map(|line| {
                let width = dedent_width(buf, line, ctx);
                (width > 0)
                    .then(|| Edit::delete(Range::new(Pos::new(line, 0), Pos::new(line, width))))
            })
            .collect();
        let remap_edits = edits.clone();
        (
            edits,
            Box::new(move |pos: Pos| shift_through(pos, &remap_edits)) as Box<dyn Fn(Pos) -> Pos>,
        )
    });
}

/// The minimal [`Edit`] pair — a delete of the span where `old_text` and
/// `new_text` differ, then an insert of `new_text`'s own version of that
/// span at the same spot — that turns one into the other on line `line`.
/// Empty when the two already match.
///
/// A whole-line replace (delete everything, insert the new text) would
/// collapse every column on the line to the delete's start and then move
/// all of them forward by the *entire* new line's length, losing each
/// cursor's own position relative to text the toggle didn't touch. Diffing
/// down to just the changed span keeps any column before or after it
/// exactly where [`shift_after_edit`]'s generic rules already put it, and
/// shifts only a column that actually sat inside the changed span — the
/// comment marker's own width, not the whole line's.
fn line_diff_edit(line: usize, old_text: &str, new_text: &str) -> Vec<Edit> {
    if old_text == new_text {
        return Vec::new();
    }
    let old: Vec<char> = old_text.chars().collect();
    let new: Vec<char> = new_text.chars().collect();
    let mut prefix = 0;
    while prefix < old.len() && prefix < new.len() && old[prefix] == new[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < old.len() - prefix
        && suffix < new.len() - prefix
        && old[old.len() - 1 - suffix] == new[new.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let old_mid_start = prefix;
    let old_mid_end = old.len() - suffix;
    let mut edits = Vec::new();
    if old_mid_end > old_mid_start {
        edits.push(Edit::delete(Range::new(
            Pos::new(line, old_mid_start),
            Pos::new(line, old_mid_end),
        )));
    }
    let new_mid: String = new[prefix..new.len() - suffix].iter().collect();
    if !new_mid.is_empty() {
        edits.push(Edit::insert(Pos::new(line, old_mid_start), new_mid));
    }
    edits
}

/// `Ctrl+/` — toggles comments on every line every merged block of
/// selections touches, using [`comment::resolve_comment_style`] for
/// [`HostContext::language_id`]. Shares [`vscode_indent`]'s block-merging,
/// so a line two cursors share is toggled once rather than twice (which,
/// for a toggle, would comment it back out). A block with nothing to
/// toggle (every line blank) is left untouched — [`comment::compute_toggle_edits`]
/// returns `None` for it.
fn vscode_toggle_comment<B: TextBuffer>(buf: &mut B, sel: &mut Selections, ctx: &HostContext) {
    let style = comment::resolve_comment_style(&ctx.language_id, &ctx.comment_overrides);
    transform_line_blocks(buf, sel, false, |buf, start, end| {
        let old_lines: Vec<String> = (start..=end)
            .map(|line| buf.line(line).unwrap_or_default().to_string())
            .collect();
        let line_refs: Vec<&str> = old_lines.iter().map(String::as_str).collect();
        let Some(line_edits) = comment::compute_toggle_edits(
            &line_refs,
            &style.line,
            &style.block_open,
            &style.block_close,
        ) else {
            return (
                Vec::new(),
                Box::new(|pos: Pos| pos) as Box<dyn Fn(Pos) -> Pos>,
            );
        };

        let mut edits = Vec::new();
        for line_edit in &line_edits {
            let line = start + line_edit.line_idx;
            edits.extend(line_diff_edit(
                line,
                &old_lines[line_edit.line_idx],
                &line_edit.new_text,
            ));
        }
        let remap_edits = edits.clone();
        (
            edits,
            Box::new(move |pos: Pos| shift_through(pos, &remap_edits)) as Box<dyn Fn(Pos) -> Pos>,
        )
    });
}

/// The `Ctrl+K` chord's second key: `Ctrl+C` ("Add Line Comment") and
/// `Ctrl+U` ("Remove Line Comment") both run [`vscode_toggle_comment`] —
/// this engine has one comment-toggle grammar, same as `Ctrl+/`, rather
/// than separate force-add/force-remove passes. Any other second key, or
/// one not held with `Ctrl`, is ignored.
fn vscode_ctrl_k_dispatch<B: TextBuffer>(
    key: Key,
    mods: Modifiers,
    buf: &mut B,
    sel: &mut Selections,
    ctx: &HostContext,
) -> Vec<Effect> {
    let plain_ctrl = mods.ctrl && !mods.shift && !mods.alt && !mods.cmd;
    if plain_ctrl {
        match key {
            Key::Char('c') | Key::Char('C') | Key::Char('u') | Key::Char('U') => {
                vscode_toggle_comment(buf, sel, ctx);
            }
            _ => {}
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use quadraui_text::VecBuffer;

    fn ctrl() -> Modifiers {
        Modifiers {
            ctrl: true,
            ..Modifiers::default()
        }
    }

    fn shift() -> Modifiers {
        Modifiers {
            shift: true,
            ..Modifiers::default()
        }
    }

    fn alt() -> Modifiers {
        Modifiers {
            alt: true,
            ..Modifiers::default()
        }
    }

    fn shift_alt() -> Modifiers {
        Modifiers {
            shift: true,
            alt: true,
            ..Modifiers::default()
        }
    }

    fn ctrl_shift() -> Modifiers {
        Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        }
    }

    fn cmd() -> Modifiers {
        Modifiers {
            cmd: true,
            ..Modifiers::default()
        }
    }

    fn cmd_shift() -> Modifiers {
        Modifiers {
            cmd: true,
            shift: true,
            ..Modifiers::default()
        }
    }

    fn head_after<B: TextBuffer>(
        engine: &mut EditEngine,
        key: Key,
        mods: Modifiers,
        buf: &mut B,
        sel: &mut Selections,
        ctx: &HostContext,
    ) -> Pos {
        engine.handle_key(key, mods, buf, sel, ctx);
        sel.primary().head
    }

    #[test]
    fn right_moves_one_char_and_wraps_to_next_line() {
        let mut buf = VecBuffer::from_text("ab\ncd");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();

        assert_eq!(
            head_after(
                &mut engine,
                Key::Named(NamedKey::Right),
                Modifiers::default(),
                &mut buf,
                &mut sel,
                &ctx
            ),
            Pos::new(0, 1)
        );
        head_after(
            &mut engine,
            Key::Named(NamedKey::Right),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 2));
        assert_eq!(
            head_after(
                &mut engine,
                Key::Named(NamedKey::Right),
                Modifiers::default(),
                &mut buf,
                &mut sel,
                &ctx
            ),
            Pos::new(1, 0)
        );
    }

    #[test]
    fn right_is_a_no_op_at_the_end_of_the_buffer() {
        let mut buf = VecBuffer::from_text("a");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));

        head_after(
            &mut engine,
            Key::Named(NamedKey::Right),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 1));
    }

    #[test]
    fn left_moves_one_char_and_wraps_to_previous_line() {
        let mut buf = VecBuffer::from_text("ab\ncd");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(1, 0));

        head_after(
            &mut engine,
            Key::Named(NamedKey::Left),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 2));
    }

    #[test]
    fn left_is_a_no_op_at_the_start_of_the_buffer() {
        let mut buf = VecBuffer::from_text("ab");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();

        head_after(
            &mut engine,
            Key::Named(NamedKey::Left),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 0));
    }

    #[test]
    fn up_and_down_clamp_the_column_and_keep_the_goal_column() {
        let mut buf = VecBuffer::from_text("abcdef\nhi");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 5));

        head_after(
            &mut engine,
            Key::Named(NamedKey::Down),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(1, 2));

        head_after(
            &mut engine,
            Key::Named(NamedKey::Up),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 5));
    }

    #[test]
    fn up_and_down_are_no_ops_at_the_buffer_edges() {
        let mut buf = VecBuffer::from_text("a\nb");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();

        head_after(
            &mut engine,
            Key::Named(NamedKey::Up),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 0));

        sel = Selections::cursor(Pos::new(1, 1));
        head_after(
            &mut engine,
            Key::Named(NamedKey::Down),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(1, 1));
    }

    #[test]
    fn home_toggles_between_first_non_blank_and_column_zero() {
        let mut buf = VecBuffer::from_text("  abc");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 4));

        head_after(
            &mut engine,
            Key::Named(NamedKey::Home),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 2));

        head_after(
            &mut engine,
            Key::Named(NamedKey::Home),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 0));

        head_after(
            &mut engine,
            Key::Named(NamedKey::Home),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 2));
    }

    #[test]
    fn home_on_an_all_blank_line_toggles_end_and_column_zero() {
        // An all-blank line has no non-blank column to stop at, so the
        // first-non-blank landing is the line's own length (its end) — the
        // same toggle as any other line, just with "first non-blank" and
        // "end of line" coinciding.
        let mut buf = VecBuffer::from_text("   ");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));

        head_after(
            &mut engine,
            Key::Named(NamedKey::Home),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 3));

        head_after(
            &mut engine,
            Key::Named(NamedKey::Home),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 0));
    }

    #[test]
    fn end_goes_to_one_past_the_last_character() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();

        head_after(
            &mut engine,
            Key::Named(NamedKey::End),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 3));
    }

    #[test]
    fn ctrl_home_and_end_go_to_the_buffer_edges() {
        let mut buf = VecBuffer::from_text("abc\ndefgh");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));

        head_after(
            &mut engine,
            Key::Named(NamedKey::End),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(1, 5));

        head_after(
            &mut engine,
            Key::Named(NamedKey::Home),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 0));
    }

    #[test]
    fn page_up_and_down_move_by_viewport_rows_clamped_to_the_buffer() {
        let text = (0..50)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let mut buf = VecBuffer::from_text(&text);
        let ctx = HostContext {
            viewport_rows: 10,
            ..HostContext::default()
        };
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();

        head_after(
            &mut engine,
            Key::Named(NamedKey::PageDown),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head.line, 10);

        sel = Selections::cursor(Pos::new(5, 0));
        head_after(
            &mut engine,
            Key::Named(NamedKey::PageUp),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head.line, 0);

        sel = Selections::cursor(Pos::new(45, 0));
        head_after(
            &mut engine,
            Key::Named(NamedKey::PageDown),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head.line, 49);
    }

    #[test]
    fn ctrl_right_moves_word_by_word() {
        let mut buf = VecBuffer::from_text("foo bar.baz");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();

        head_after(
            &mut engine,
            Key::Named(NamedKey::Right),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 4), "lands at 'bar'");

        head_after(
            &mut engine,
            Key::Named(NamedKey::Right),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(
            sel.primary().head,
            Pos::new(0, 7),
            "stops at the '.' separator"
        );

        head_after(
            &mut engine,
            Key::Named(NamedKey::Right),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 8), "lands at 'baz'");

        head_after(
            &mut engine,
            Key::Named(NamedKey::Right),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 11), "end of buffer");
    }

    #[test]
    fn ctrl_left_moves_word_by_word() {
        let mut buf = VecBuffer::from_text("foo bar.baz");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 11));

        head_after(
            &mut engine,
            Key::Named(NamedKey::Left),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 8), "lands at 'baz'");

        head_after(
            &mut engine,
            Key::Named(NamedKey::Left),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(
            sel.primary().head,
            Pos::new(0, 7),
            "stops at the '.' separator"
        );

        head_after(
            &mut engine,
            Key::Named(NamedKey::Left),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 4), "lands at 'bar'");

        head_after(
            &mut engine,
            Key::Named(NamedKey::Left),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 0), "lands at 'foo'");

        head_after(
            &mut engine,
            Key::Named(NamedKey::Left),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(
            sel.primary().head,
            Pos::new(0, 0),
            "no-op at start of buffer"
        );
    }

    #[test]
    fn word_motions_cross_blank_lines() {
        // A blank line (or a run of several) is treated as part of the
        // separator run between words, not a word of its own — one
        // `Ctrl+Right` from the start of "foo" lands straight on "bar",
        // skipping the blank line entirely.
        let mut buf = VecBuffer::from_text("foo\n\nbar");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();

        head_after(
            &mut engine,
            Key::Named(NamedKey::Right),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(2, 0));

        head_after(
            &mut engine,
            Key::Named(NamedKey::Left),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().head, Pos::new(0, 0));
    }

    #[test]
    fn every_selection_moves_independently() {
        let mut buf = VecBuffer::from_text("abcdef");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));
        sel.push(Selection::cursor(Pos::new(0, 4)));

        engine.handle_key(
            Key::Named(NamedKey::Right),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        let heads: Vec<Pos> = sel.iter().map(|s| s.head).collect();
        assert_eq!(heads, vec![Pos::new(0, 2), Pos::new(0, 5)]);
    }

    #[test]
    fn an_unhandled_key_leaves_selections_untouched() {
        // `F5` has no binding in this keymap.
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));

        let effects = engine.handle_key(
            Key::Named(NamedKey::F(5)),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert!(effects.is_empty());
        assert_eq!(buf.text(), "abc");
        assert_eq!(sel.primary().head, Pos::new(0, 1));
    }

    #[test]
    fn shift_right_extends_the_selection_keeping_the_anchor() {
        let mut buf = VecBuffer::from_text("abcdef");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));

        engine.handle_key(
            Key::Named(NamedKey::Right),
            shift(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().anchor, Pos::new(0, 1));
        assert_eq!(sel.primary().head, Pos::new(0, 2));

        engine.handle_key(
            Key::Named(NamedKey::Right),
            shift(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().anchor, Pos::new(0, 1));
        assert_eq!(sel.primary().head, Pos::new(0, 3));
    }

    #[test]
    fn shift_left_extends_backwards_reversing_the_selection() {
        let mut buf = VecBuffer::from_text("abcdef");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 3));

        engine.handle_key(
            Key::Named(NamedKey::Left),
            shift(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary().anchor, Pos::new(0, 3));
        assert_eq!(sel.primary().head, Pos::new(0, 2));
        assert!(sel.primary().is_reversed());
    }

    #[test]
    fn a_plain_motion_after_extending_collapses_to_the_new_head() {
        let mut buf = VecBuffer::from_text("abcdef");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));

        engine.handle_key(
            Key::Named(NamedKey::Right),
            shift(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        engine.handle_key(
            Key::Named(NamedKey::Right),
            shift(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(
            sel.primary(),
            &Selection::new(Pos::new(0, 1), Pos::new(0, 3))
        );

        // The next motion without Shift collapses to a cursor at the
        // selection's end without moving further — the same "dismiss the
        // selection onto the edge the key points at" transition an arrow
        // key without Shift makes in VS Code.
        engine.handle_key(
            Key::Named(NamedKey::Right),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary(), &Selection::cursor(Pos::new(0, 3)));
    }

    #[test]
    fn a_plain_left_after_extending_collapses_to_the_selection_start() {
        let mut buf = VecBuffer::from_text("abcdef");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 3));

        engine.handle_key(
            Key::Named(NamedKey::Left),
            shift(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        engine.handle_key(
            Key::Named(NamedKey::Left),
            shift(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(
            sel.primary(),
            &Selection::new(Pos::new(0, 3), Pos::new(0, 1))
        );
        assert!(sel.primary().is_reversed());

        // The next motion without Shift collapses to a cursor at the
        // (reversed) selection's start without moving further.
        engine.handle_key(
            Key::Named(NamedKey::Left),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.primary(), &Selection::cursor(Pos::new(0, 1)));
    }

    #[test]
    fn shift_ctrl_right_extends_by_word() {
        let mut buf = VecBuffer::from_text("foo bar");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();

        let mods = Modifiers {
            shift: true,
            ctrl: true,
            ..Modifiers::default()
        };
        engine.handle_key(Key::Named(NamedKey::Right), mods, &mut buf, &mut sel, &ctx);
        assert_eq!(
            sel.primary(),
            &Selection::new(Pos::new(0, 0), Pos::new(0, 4))
        );
    }

    #[test]
    fn shift_extends_every_selection_independently() {
        let mut buf = VecBuffer::from_text("abcdef");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));
        sel.push(Selection::cursor(Pos::new(0, 4)));

        engine.handle_key(
            Key::Named(NamedKey::Right),
            shift(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        let selections: Vec<Selection> = sel.iter().copied().collect();
        assert_eq!(
            selections,
            vec![
                Selection::new(Pos::new(0, 1), Pos::new(0, 2)),
                Selection::new(Pos::new(0, 4), Pos::new(0, 5)),
            ]
        );
    }

    #[test]
    fn ctrl_l_selects_the_current_line_and_grows_on_repeat() {
        let mut buf = VecBuffer::from_text("foo\nbar\nbaz");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));

        engine.handle_key(Key::Char('l'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(
            sel.primary(),
            &Selection::new(Pos::new(0, 0), Pos::new(1, 0))
        );

        // Pressed again on an already whole-line selection, grows by one
        // more line rather than shrinking back to the first.
        engine.handle_key(Key::Char('l'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(
            sel.primary(),
            &Selection::new(Pos::new(0, 0), Pos::new(2, 0))
        );
    }

    #[test]
    fn ctrl_l_on_the_last_line_selects_to_its_end_instead_of_past_the_buffer() {
        let mut buf = VecBuffer::from_text("foo\nbar");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(1, 1));

        engine.handle_key(Key::Char('L'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(
            sel.primary(),
            &Selection::new(Pos::new(1, 0), Pos::new(1, 3))
        );

        // A second press on this now-final selection is a no-op: there's
        // no further line to grow into.
        engine.handle_key(Key::Char('L'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(
            sel.primary(),
            &Selection::new(Pos::new(1, 0), Pos::new(1, 3))
        );
    }

    #[test]
    fn ctrl_l_covers_every_line_a_multi_line_selection_touches() {
        let mut buf = VecBuffer::from_text("foo\nbar\nbaz\nqux");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::single(Selection::new(Pos::new(0, 2), Pos::new(2, 1)));

        engine.handle_key(Key::Char('l'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(
            sel.primary(),
            &Selection::new(Pos::new(0, 0), Pos::new(3, 0))
        );
    }

    #[test]
    fn ctrl_a_selects_the_whole_buffer_and_drops_extra_selections() {
        let mut buf = VecBuffer::from_text("foo\nbar\nbaz");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(1, 1));
        sel.push(Selection::cursor(Pos::new(2, 0)));

        engine.handle_key(Key::Char('a'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(sel.len(), 1);
        assert_eq!(
            sel.primary(),
            &Selection::new(Pos::new(0, 0), Pos::new(2, 3))
        );
    }

    #[test]
    fn ctrl_c_with_no_selection_copies_the_whole_line_linewise() {
        let mut buf = VecBuffer::from_text("foo\nbar\nbaz");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(1, 2));

        let effects = engine.handle_key(Key::Char('c'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(
            effects,
            vec![Effect::ClipboardSet {
                text: "bar\n".to_string(),
                linewise: true,
            }]
        );
        // Copying never moves the cursor or touches the buffer.
        assert_eq!(sel.primary(), &Selection::cursor(Pos::new(1, 2)));
        assert_eq!(buf.text(), "foo\nbar\nbaz");
    }

    #[test]
    fn ctrl_c_with_a_selection_copies_just_that_text_charwise() {
        let mut buf = VecBuffer::from_text("foobar");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::single(Selection::new(Pos::new(0, 3), Pos::new(0, 6)));

        let effects = engine.handle_key(Key::Char('C'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(
            effects,
            vec![Effect::ClipboardSet {
                text: "bar".to_string(),
                linewise: false,
            }]
        );
    }

    #[test]
    fn ctrl_x_with_no_selection_cuts_the_whole_line_and_its_newline() {
        let mut buf = VecBuffer::from_text("foo\nbar\nbaz");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(1, 2));

        let effects = engine.handle_key(Key::Char('x'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(
            effects,
            vec![Effect::ClipboardSet {
                text: "bar\n".to_string(),
                linewise: true,
            }]
        );
        assert_eq!(buf.text(), "foo\nbaz");
        assert_eq!(sel.primary(), &Selection::cursor(Pos::new(1, 0)));
    }

    #[test]
    fn ctrl_x_on_the_last_line_only_empties_it() {
        // No further line's newline to remove, so cutting the last line
        // leaves it present but empty rather than merging upward.
        let mut buf = VecBuffer::from_text("foo\nbar");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(1, 1));

        engine.handle_key(Key::Char('x'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "foo\n");
        assert_eq!(buf.line_count(), 2);
    }

    #[test]
    fn ctrl_x_with_a_selection_cuts_just_that_text() {
        let mut buf = VecBuffer::from_text("foobar");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::single(Selection::new(Pos::new(0, 3), Pos::new(0, 6)));

        let effects = engine.handle_key(Key::Char('X'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(
            effects,
            vec![Effect::ClipboardSet {
                text: "bar".to_string(),
                linewise: false,
            }]
        );
        assert_eq!(buf.text(), "foo");
        assert_eq!(sel.primary(), &Selection::cursor(Pos::new(0, 3)));
    }

    #[test]
    fn ctrl_x_cuts_every_selection_bottom_up_so_earlier_ones_stay_valid() {
        let mut buf = VecBuffer::from_text("one\ntwo\nthree");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));
        sel.push(Selection::cursor(Pos::new(2, 1)));

        let effects = engine.handle_key(Key::Char('x'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(
            effects,
            vec![Effect::ClipboardSet {
                text: "one\nthree\n".to_string(),
                linewise: true,
            }]
        );
        assert_eq!(buf.text(), "two\n");
        let heads: Vec<Pos> = sel.iter().map(|s| s.head).collect();
        assert_eq!(heads, vec![Pos::new(0, 0), Pos::new(1, 0)]);
    }

    #[test]
    fn ctrl_v_requests_the_clipboard_without_touching_the_buffer() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));

        let effects = engine.handle_key(Key::Char('v'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(effects, vec![Effect::ClipboardGet]);
        assert_eq!(buf.text(), "abc");
        assert_eq!(sel.primary(), &Selection::cursor(Pos::new(0, 1)));
    }

    #[test]
    fn paste_linewise_inserts_above_the_cursor_line() {
        let mut buf = VecBuffer::from_text("foo\nbar");
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(1, 2));

        let effects = engine.paste("baz\n", true, &mut buf, &mut sel);
        assert!(effects.is_empty());
        assert_eq!(buf.text(), "foo\nbaz\nbar");
        assert_eq!(sel.primary(), &Selection::cursor(Pos::new(1, 0)));
    }

    #[test]
    fn paste_charwise_inserts_inline_and_advances_the_cursor() {
        let mut buf = VecBuffer::from_text("foar");
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 2));

        engine.paste("ob", false, &mut buf, &mut sel);
        assert_eq!(buf.text(), "foobar");
        assert_eq!(sel.primary(), &Selection::cursor(Pos::new(0, 4)));
    }

    #[test]
    fn paste_charwise_with_an_embedded_newline_lands_the_cursor_on_the_new_line() {
        let mut buf = VecBuffer::from_text("ad");
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));

        engine.paste("b\nc", false, &mut buf, &mut sel);
        assert_eq!(buf.text(), "ab\ncd");
        assert_eq!(sel.primary(), &Selection::cursor(Pos::new(1, 1)));
    }

    #[test]
    fn paste_replaces_a_non_empty_selection() {
        let mut buf = VecBuffer::from_text("foobar");
        let mut engine = EditEngine::new();
        let mut sel = Selections::single(Selection::new(Pos::new(0, 3), Pos::new(0, 6)));

        engine.paste("baz", false, &mut buf, &mut sel);
        assert_eq!(buf.text(), "foobaz");
        assert_eq!(sel.primary(), &Selection::cursor(Pos::new(0, 6)));
    }

    #[test]
    fn ctrl_delete_deletes_the_word_ahead_of_the_cursor() {
        let mut buf = VecBuffer::from_text("foo bar.baz");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();

        engine.handle_key(
            Key::Named(NamedKey::Delete),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(buf.text(), "bar.baz");
        assert_eq!(sel.primary(), &Selection::cursor(Pos::new(0, 0)));
    }

    #[test]
    fn ctrl_backspace_deletes_the_word_behind_the_cursor() {
        let mut buf = VecBuffer::from_text("foo bar.baz");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 11));

        engine.handle_key(
            Key::Named(NamedKey::Backspace),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(buf.text(), "foo bar.");
        assert_eq!(sel.primary(), &Selection::cursor(Pos::new(0, 8)));
    }

    #[test]
    fn ctrl_delete_and_backspace_replace_a_non_empty_selection_instead_of_a_word() {
        let mut buf = VecBuffer::from_text("foobar");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::single(Selection::new(Pos::new(0, 1), Pos::new(0, 4)));

        engine.handle_key(
            Key::Named(NamedKey::Delete),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(buf.text(), "far");
        assert_eq!(sel.primary(), &Selection::cursor(Pos::new(0, 1)));
    }

    #[test]
    fn ctrl_delete_word_crosses_a_blank_line_like_ctrl_right_does() {
        let mut buf = VecBuffer::from_text("foo\n\nbar");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();

        engine.handle_key(
            Key::Named(NamedKey::Delete),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(buf.text(), "bar");
    }

    #[test]
    fn ctrl_backspace_deletes_the_word_behind_every_cursor() {
        // Both cursors delete across a line boundary. The second cursor's
        // own deletion (on line 2) doesn't move the first's position
        // (unaffected, it's entirely after it), but the first cursor's own
        // deletion (merging lines 0 and 1) does shift the already-settled
        // result from the second — exercising `shift_after_edit` rather
        // than just the "every edit lands after whatever's left" half of
        // `transform_each_selection_descending`'s invariant.
        let mut buf = VecBuffer::from_text("foo\nbar\nbaz");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(1, 0));
        sel.push(Selection::cursor(Pos::new(2, 3)));

        engine.handle_key(
            Key::Named(NamedKey::Backspace),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(buf.text(), "bar\n");
        let heads: Vec<Pos> = sel.iter().map(|s| s.head).collect();
        assert_eq!(heads, vec![Pos::new(0, 0), Pos::new(1, 0)]);
    }

    #[test]
    fn ctrl_x_with_two_cursors_on_one_line_removes_that_line_only_once() {
        // Both cursors collapse to the same whole-line range (line 0), so
        // naively processing them bottom-up against an already-mutated
        // buffer re-reads the range on the one-line-shorter buffer and
        // deletes the *next* line too. The two ranges are identical, so
        // they merge into a single deletion of line 0 only.
        let mut buf = VecBuffer::from_text("a\nb\nc");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 0));
        sel.push(Selection::cursor(Pos::new(0, 1)));

        let effects = engine.handle_key(Key::Char('x'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "b\nc");
        assert_eq!(
            effects,
            vec![Effect::ClipboardSet {
                text: "a\n".into(),
                linewise: true
            }]
        );
        let heads: Vec<Pos> = sel.iter().map(|s| s.head).collect();
        assert_eq!(heads, vec![Pos::new(0, 0), Pos::new(0, 0)]);
    }

    #[test]
    fn ctrl_c_with_two_cursors_on_one_line_copies_that_line_once() {
        let mut buf = VecBuffer::from_text("a\nb\nc");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(2, 0));
        sel.push(Selection::cursor(Pos::new(2, 1)));
        sel.push(Selection::cursor(Pos::new(0, 0)));

        let effects = engine.handle_key(Key::Char('c'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "a\nb\nc");
        assert_eq!(
            effects,
            vec![Effect::ClipboardSet {
                text: "c\na\n".into(),
                linewise: true
            }]
        );
    }

    #[test]
    fn ctrl_x_with_a_cursor_inside_a_selection_line_cuts_the_line_once() {
        let mut buf = VecBuffer::from_text("foo bar\nbaz");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));
        sel.push(Selection::new(Pos::new(0, 4), Pos::new(0, 7)));

        let effects = engine.handle_key(Key::Char('x'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "baz");
        assert_eq!(
            effects,
            vec![Effect::ClipboardSet {
                text: "foo bar\n".into(),
                linewise: false
            }]
        );
    }

    #[test]
    fn ctrl_backspace_with_two_cursors_in_one_word_deletes_it_only_once() {
        // The second cursor's own word-backward range reaches back past
        // the first cursor's position. Computed against the mutated
        // buffer, the first cursor's own landing position no longer
        // exists on the shortened line and `word_backward` walks past it
        // into the start of the word, wiping more than either cursor
        // targeted. Computed against the original buffer, both ranges
        // overlap and merge into a single deletion of "bar".
        let mut buf = VecBuffer::from_text("foo bar");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 5));
        sel.push(Selection::cursor(Pos::new(0, 7)));

        engine.handle_key(
            Key::Named(NamedKey::Backspace),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(buf.text(), "foo ");
        let heads: Vec<Pos> = sel.iter().map(|s| s.head).collect();
        assert_eq!(heads, vec![Pos::new(0, 4), Pos::new(0, 4)]);
    }

    #[test]
    fn alt_up_swaps_the_cursors_line_with_the_one_above_it() {
        let mut buf = VecBuffer::from_text("x\na\nb\nc");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(2, 1));

        engine.handle_key(Key::Named(NamedKey::Up), alt(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "x\nb\na\nc");
        assert_eq!(sel.primary().head, Pos::new(1, 1));
    }

    #[test]
    fn alt_up_is_a_noop_on_the_first_line() {
        let mut buf = VecBuffer::from_text("a\nb");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 0));

        engine.handle_key(Key::Named(NamedKey::Up), alt(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "a\nb");
        assert_eq!(sel.primary().head, Pos::new(0, 0));
    }

    #[test]
    fn alt_up_with_two_cursors_on_one_line_moves_the_shared_line_once() {
        let mut buf = VecBuffer::from_text("x\nbb\ny");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(1, 0));
        sel.push(Selection::cursor(Pos::new(1, 2)));

        engine.handle_key(Key::Named(NamedKey::Up), alt(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "bb\nx\ny");
        let heads: Vec<Pos> = sel.iter().map(|s| s.head).collect();
        assert_eq!(heads, vec![Pos::new(0, 0), Pos::new(0, 2)]);
    }

    #[test]
    fn alt_up_with_cursors_on_adjacent_lines_moves_them_as_one_block() {
        let mut buf = VecBuffer::from_text("l0\nl1\nl2\nl3");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(1, 0));
        sel.push(Selection::cursor(Pos::new(2, 0)));

        engine.handle_key(Key::Named(NamedKey::Up), alt(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "l1\nl2\nl0\nl3");
        let heads: Vec<Pos> = sel.iter().map(|s| s.head).collect();
        assert_eq!(heads, vec![Pos::new(0, 0), Pos::new(1, 0)]);
    }

    #[test]
    fn alt_up_on_the_last_line_at_eol_lands_the_cursor_on_the_moved_text() {
        let mut buf = VecBuffer::from_text("x\na");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(1, 1));

        engine.handle_key(Key::Named(NamedKey::Up), alt(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "a\nx");
        assert_eq!(sel.primary().head, Pos::new(0, 1));
    }

    #[test]
    fn alt_down_swaps_the_cursors_line_with_the_one_below_it() {
        let mut buf = VecBuffer::from_text("a\nb\nc\nd");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(1, 0));

        engine.handle_key(Key::Named(NamedKey::Down), alt(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "a\nc\nb\nd");
        assert_eq!(sel.primary().head, Pos::new(2, 0));
    }

    #[test]
    fn alt_down_is_a_noop_on_the_last_line() {
        let mut buf = VecBuffer::from_text("a\nb");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(1, 0));

        engine.handle_key(Key::Named(NamedKey::Down), alt(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "a\nb");
        assert_eq!(sel.primary().head, Pos::new(1, 0));
    }

    #[test]
    fn alt_down_onto_the_buffers_last_line_leaves_no_stray_blank_line() {
        let mut buf = VecBuffer::from_text("a\nb\nc");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(1, 0));

        engine.handle_key(Key::Named(NamedKey::Down), alt(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "a\nc\nb");
        assert_eq!(sel.primary().head, Pos::new(2, 0));
    }

    #[test]
    fn shift_alt_up_duplicates_the_line_above_itself_and_stays_put() {
        let mut buf = VecBuffer::from_text("a\nb");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(1, 0));

        engine.handle_key(
            Key::Named(NamedKey::Up),
            shift_alt(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(buf.text(), "a\nb\nb");
        assert_eq!(sel.primary().head, Pos::new(1, 0));
    }

    #[test]
    fn shift_alt_down_duplicates_the_line_below_itself_and_follows_it() {
        let mut buf = VecBuffer::from_text("a\nb");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 0));

        engine.handle_key(
            Key::Named(NamedKey::Down),
            shift_alt(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(buf.text(), "a\na\nb");
        assert_eq!(sel.primary().head, Pos::new(1, 0));
    }

    #[test]
    fn shift_alt_up_with_two_cursors_on_one_line_duplicates_it_once() {
        let mut buf = VecBuffer::from_text("ab\nc");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 0));
        sel.push(Selection::cursor(Pos::new(0, 2)));

        engine.handle_key(
            Key::Named(NamedKey::Up),
            shift_alt(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(buf.text(), "ab\nab\nc");
        let heads: Vec<Pos> = sel.iter().map(|s| s.head).collect();
        assert_eq!(heads, vec![Pos::new(0, 0), Pos::new(0, 2)]);
    }

    #[test]
    fn ctrl_shift_k_deletes_the_cursors_line() {
        let mut buf = VecBuffer::from_text("a\nb\nc");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(1, 0));

        engine.handle_key(Key::Char('k'), ctrl_shift(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "a\nc");
        assert_eq!(sel.primary().head, Pos::new(1, 0));
    }

    #[test]
    fn ctrl_shift_k_with_two_cursors_on_adjacent_lines_deletes_both_once() {
        let mut buf = VecBuffer::from_text("a\nb\nc\nd");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(1, 0));
        sel.push(Selection::cursor(Pos::new(2, 0)));

        engine.handle_key(Key::Char('k'), ctrl_shift(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "a\nd");
        let heads: Vec<Pos> = sel.iter().map(|s| s.head).collect();
        assert_eq!(heads, vec![Pos::new(1, 0), Pos::new(1, 0)]);
    }

    #[test]
    fn ctrl_enter_inserts_a_blank_line_below_and_moves_the_cursor_onto_it() {
        let mut buf = VecBuffer::from_text("a\nb");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 0));

        engine.handle_key(
            Key::Named(NamedKey::Enter),
            ctrl(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(buf.text(), "a\n\nb");
        assert_eq!(sel.primary().head, Pos::new(1, 0));
    }

    #[test]
    fn ctrl_shift_enter_inserts_a_blank_line_above_and_moves_the_cursor_onto_it() {
        let mut buf = VecBuffer::from_text("a\nb");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 0));

        engine.handle_key(
            Key::Named(NamedKey::Enter),
            ctrl_shift(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(buf.text(), "\na\nb");
        assert_eq!(sel.primary().head, Pos::new(0, 0));
    }

    #[test]
    fn ctrl_bracket_right_indents_every_touched_line_with_spaces_by_default() {
        let mut buf = VecBuffer::from_text("a\nb");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::single(Selection::new(Pos::new(0, 0), Pos::new(1, 1)));

        engine.handle_key(Key::Char(']'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "    a\n    b");
        // The selection starts at the first line's indentation, so its
        // start stays put (VS Code's `ShiftCommand`).
        assert_eq!(sel.primary().anchor, Pos::new(0, 0));
        assert_eq!(sel.primary().head, Pos::new(1, 5));
    }

    #[test]
    fn ctrl_bracket_right_with_two_cursors_on_one_line_indents_it_once() {
        let mut buf = VecBuffer::from_text("x");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 0));
        sel.push(Selection::cursor(Pos::new(0, 1)));

        engine.handle_key(Key::Char(']'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "    x");
    }

    #[test]
    fn ctrl_bracket_right_inserts_a_tab_when_insert_spaces_is_false() {
        let mut buf = VecBuffer::from_text("a");
        let ctx = HostContext {
            insert_spaces: false,
            ..HostContext::default()
        };
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 0));

        engine.handle_key(Key::Char(']'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "\ta");
        assert_eq!(sel.primary().head, Pos::new(0, 1));
    }

    #[test]
    fn ctrl_bracket_left_removes_a_leading_tab_or_up_to_indent_size_spaces() {
        let mut buf = VecBuffer::from_text("\tx\n    y");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::single(Selection::new(Pos::new(0, 0), Pos::new(1, 5)));

        engine.handle_key(Key::Char('['), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "x\ny");
        assert_eq!(sel.primary().anchor, Pos::new(0, 0));
        assert_eq!(sel.primary().head, Pos::new(1, 1));
    }

    #[test]
    fn ctrl_bracket_left_with_two_cursors_on_one_line_outdents_it_once() {
        let mut buf = VecBuffer::from_text("        x");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 0));
        sel.push(Selection::cursor(Pos::new(0, 8)));

        engine.handle_key(Key::Char('['), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "    x");
    }

    #[test]
    fn ctrl_bracket_left_is_a_noop_on_a_line_with_no_leading_whitespace() {
        let mut buf = VecBuffer::from_text("x");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 0));

        engine.handle_key(Key::Char('['), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "x");
        assert_eq!(sel.primary().head, Pos::new(0, 0));
    }

    #[test]
    fn ctrl_g_asks_the_host_to_go_to_a_line_without_touching_the_buffer() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));

        let effects = engine.handle_key(Key::Char('g'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(
            effects,
            vec![Effect::HostCommand("goToLine".to_string(), Vec::new())]
        );
        assert_eq!(buf.text(), "abc");
        assert_eq!(sel.primary().head, Pos::new(0, 1));
    }

    fn rust_ctx() -> HostContext {
        HostContext {
            language_id: "rust".to_string(),
            ..HostContext::default()
        }
    }

    #[test]
    fn ctrl_slash_comments_out_the_cursors_line_and_shifts_the_cursor_past_the_marker() {
        let mut buf = VecBuffer::from_text("let x = 1;");
        let ctx = rust_ctx();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 4));

        engine.handle_key(Key::Char('/'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "// let x = 1;");
        assert_eq!(sel.primary().head, Pos::new(0, 7));
    }

    #[test]
    fn ctrl_slash_uncomments_an_already_commented_line() {
        let mut buf = VecBuffer::from_text("// let x = 1;");
        let ctx = rust_ctx();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 7));

        engine.handle_key(Key::Char('/'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "let x = 1;");
        assert_eq!(sel.primary().head, Pos::new(0, 4));
    }

    #[test]
    fn ctrl_slash_toggles_every_line_a_selection_spans() {
        let mut buf = VecBuffer::from_text("a\nb\nc");
        let ctx = rust_ctx();
        let mut engine = EditEngine::new();
        let mut sel = Selections::single(Selection::new(Pos::new(0, 0), Pos::new(1, 1)));

        engine.handle_key(Key::Char('/'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "// a\n// b\nc");
    }

    #[test]
    fn ctrl_slash_with_no_language_id_falls_back_to_hash_comments() {
        let mut buf = VecBuffer::from_text("x = 1");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 0));

        engine.handle_key(Key::Char('/'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "# x = 1");
    }

    #[test]
    fn ctrl_slash_uses_block_comments_for_a_block_only_language() {
        let mut buf = VecBuffer::from_text("<div>");
        let ctx = HostContext {
            language_id: "html".to_string(),
            ..HostContext::default()
        };
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 0));

        engine.handle_key(Key::Char('/'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "<!-- <div> -->");
    }

    #[test]
    fn ctrl_slash_with_two_cursors_on_one_line_toggles_it_once() {
        let mut buf = VecBuffer::from_text("x");
        let ctx = rust_ctx();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 0));
        sel.push(Selection::cursor(Pos::new(0, 1)));

        engine.handle_key(Key::Char('/'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "// x");
    }

    #[test]
    fn ctrl_slash_honours_a_host_comment_override() {
        let mut buf = VecBuffer::from_text("x = 1");
        let mut ctx = HostContext {
            language_id: "rust".to_string(),
            ..HostContext::default()
        };
        ctx.comment_overrides.insert(
            "rust".to_string(),
            CommentStyleOwned {
                line: "##".to_string(),
                block_open: String::new(),
                block_close: String::new(),
            },
        );
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 0));

        engine.handle_key(Key::Char('/'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "## x = 1");
    }

    #[test]
    fn ctrl_k_then_ctrl_c_comments_out_the_line() {
        let mut buf = VecBuffer::from_text("let x = 1;");
        let ctx = rust_ctx();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 0));

        engine.handle_key(Key::Char('k'), ctrl(), &mut buf, &mut sel, &ctx);
        engine.handle_key(Key::Char('c'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "// let x = 1;");
    }

    #[test]
    fn ctrl_k_then_ctrl_u_uncomments_the_line() {
        let mut buf = VecBuffer::from_text("// let x = 1;");
        let ctx = rust_ctx();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 0));

        engine.handle_key(Key::Char('k'), ctrl(), &mut buf, &mut sel, &ctx);
        engine.handle_key(Key::Char('u'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "let x = 1;");
    }

    #[test]
    fn ctrl_k_with_an_unrecognised_second_key_is_a_noop_and_clears_the_pending_chord() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = rust_ctx();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));

        engine.handle_key(Key::Char('k'), ctrl(), &mut buf, &mut sel, &ctx);
        engine.handle_key(Key::Char('z'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "abc");

        // The chord was consumed, not left pending — a later `Ctrl+/`
        // still runs the plain toggle rather than another chord dispatch.
        engine.handle_key(Key::Char('/'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(buf.text(), "// abc");
    }

    // ── Typing ───────────────────────────────────────────────────────────

    #[test]
    fn typing_a_plain_character_inserts_it_and_advances_the_cursor() {
        let mut buf = VecBuffer::from_text("ac");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));

        engine.handle_key(
            Key::Char('b'),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(buf.text(), "abc");
        assert_eq!(sel.primary(), &Selection::cursor(Pos::new(0, 2)));
    }

    #[test]
    fn typing_replaces_a_non_empty_selection() {
        let mut buf = VecBuffer::from_text("foobar");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::single(Selection::new(Pos::new(0, 3), Pos::new(0, 6)));

        engine.handle_key(
            Key::Char('!'),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(buf.text(), "foo!");
        assert_eq!(sel.primary(), &Selection::cursor(Pos::new(0, 4)));
    }

    #[test]
    fn plain_enter_splits_the_line_at_the_cursor() {
        let mut buf = VecBuffer::from_text("abcd");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 2));

        engine.handle_key(
            Key::Named(NamedKey::Enter),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(buf.text(), "ab\ncd");
        assert_eq!(sel.primary(), &Selection::cursor(Pos::new(1, 0)));
    }

    #[test]
    fn plain_backspace_deletes_the_character_behind_the_cursor() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 2));

        engine.handle_key(
            Key::Named(NamedKey::Backspace),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(buf.text(), "ac");
        assert_eq!(sel.primary(), &Selection::cursor(Pos::new(0, 1)));
    }

    #[test]
    fn plain_backspace_is_a_no_op_at_the_start_of_the_buffer() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 0));

        engine.handle_key(
            Key::Named(NamedKey::Backspace),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(buf.text(), "abc");
    }

    #[test]
    fn plain_backspace_deletes_a_non_empty_selection_instead_of_one_character() {
        let mut buf = VecBuffer::from_text("abcd");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::single(Selection::new(Pos::new(0, 1), Pos::new(0, 3)));

        engine.handle_key(
            Key::Named(NamedKey::Backspace),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(buf.text(), "ad");
        assert_eq!(sel.primary(), &Selection::cursor(Pos::new(0, 1)));
    }

    #[test]
    fn plain_delete_removes_the_character_ahead_of_the_cursor() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));

        engine.handle_key(
            Key::Named(NamedKey::Delete),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(buf.text(), "ac");
        assert_eq!(sel.primary(), &Selection::cursor(Pos::new(0, 1)));
    }

    #[test]
    fn typing_two_cursors_inserts_at_both_independently() {
        let mut buf = VecBuffer::from_text("a\nb");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));
        sel.push(Selection::cursor(Pos::new(1, 1)));

        engine.handle_key(
            Key::Char('x'),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(buf.text(), "ax\nbx");
        let heads: Vec<Pos> = sel.iter().map(|s| s.head).collect();
        assert_eq!(heads, vec![Pos::new(0, 2), Pos::new(1, 2)]);
    }

    // ── Multi-cursor ─────────────────────────────────────────────────────

    fn ctrl_alt() -> Modifiers {
        Modifiers {
            ctrl: true,
            alt: true,
            ..Modifiers::default()
        }
    }

    #[test]
    fn ctrl_d_first_press_selects_the_word_under_the_cursor() {
        let mut buf = VecBuffer::from_text("foo bar");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));

        engine.handle_key(Key::Char('d'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(sel.len(), 1);
        assert_eq!(
            sel.primary(),
            &Selection::new(Pos::new(0, 0), Pos::new(0, 3))
        );
    }

    #[test]
    fn ctrl_d_again_adds_the_next_occurrence_as_a_new_primary_selection() {
        let mut buf = VecBuffer::from_text("foo bar foo");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));

        engine.handle_key(Key::Char('d'), ctrl(), &mut buf, &mut sel, &ctx);
        engine.handle_key(Key::Char('d'), ctrl(), &mut buf, &mut sel, &ctx);

        assert_eq!(sel.len(), 2);
        let ranges: Vec<(Pos, Pos)> = sel.iter().map(|s| (s.anchor, s.head)).collect();
        assert_eq!(
            ranges,
            vec![
                (Pos::new(0, 0), Pos::new(0, 3)),
                (Pos::new(0, 8), Pos::new(0, 11)),
            ]
        );
        assert_eq!(sel.primary_index(), 1);
    }

    #[test]
    fn ctrl_d_wraps_around_to_the_start_of_the_buffer() {
        let mut buf = VecBuffer::from_text("foo bar foo");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        // Start on the *second* "foo" so the next occurrence search has to
        // wrap back around to the first one.
        let mut sel = Selections::cursor(Pos::new(0, 9));

        engine.handle_key(Key::Char('d'), ctrl(), &mut buf, &mut sel, &ctx);
        engine.handle_key(Key::Char('d'), ctrl(), &mut buf, &mut sel, &ctx);

        assert_eq!(sel.len(), 2);
        assert_eq!(
            sel.primary(),
            &Selection::new(Pos::new(0, 0), Pos::new(0, 3))
        );
    }

    #[test]
    fn ctrl_d_finds_the_middle_occurrence_after_the_search_has_wrapped() {
        // Starting on the *last* "foo" forces the second press to wrap
        // (to the first "foo"), so by the third press the bottommost
        // selection's end ((0,11), from the first "foo"'s wrapped-to
        // match) sits *before* the primary's own end ((0,3)). Searching
        // from the bottommost selection's end re-finds that same wrapped
        // match and gets stuck; searching from the primary's own end (the
        // most recently added selection) correctly walks on to the middle
        // "foo" instead.
        let mut buf = VecBuffer::from_text("foo foo foo");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 9));

        engine.handle_key(Key::Char('d'), ctrl(), &mut buf, &mut sel, &ctx);
        engine.handle_key(Key::Char('d'), ctrl(), &mut buf, &mut sel, &ctx);
        engine.handle_key(Key::Char('d'), ctrl(), &mut buf, &mut sel, &ctx);
        engine.handle_key(Key::Char('d'), ctrl(), &mut buf, &mut sel, &ctx);

        assert_eq!(sel.len(), 3);
        let mut ranges: Vec<(Pos, Pos)> = sel.iter().map(|s| (s.anchor, s.head)).collect();
        ranges.sort();
        assert_eq!(
            ranges,
            vec![
                (Pos::new(0, 0), Pos::new(0, 3)),
                (Pos::new(0, 4), Pos::new(0, 7)),
                (Pos::new(0, 8), Pos::new(0, 11)),
            ]
        );
    }

    #[test]
    fn ctrl_d_is_a_no_op_with_no_further_occurrence() {
        let mut buf = VecBuffer::from_text("foo bar");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));

        engine.handle_key(Key::Char('d'), ctrl(), &mut buf, &mut sel, &ctx);
        engine.handle_key(Key::Char('d'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(sel.len(), 1);
    }

    #[test]
    fn ctrl_shift_l_selects_every_occurrence_of_the_word() {
        let mut buf = VecBuffer::from_text("foo bar foo foo");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 0));

        engine.handle_key(Key::Char('l'), ctrl_shift(), &mut buf, &mut sel, &ctx);
        assert_eq!(sel.len(), 3);
        let ranges: Vec<(Pos, Pos)> = sel.iter().map(|s| (s.anchor, s.head)).collect();
        assert_eq!(
            ranges,
            vec![
                (Pos::new(0, 0), Pos::new(0, 3)),
                (Pos::new(0, 8), Pos::new(0, 11)),
                (Pos::new(0, 12), Pos::new(0, 15)),
            ]
        );
        // The original word stays primary.
        assert_eq!(sel.primary_index(), 0);
    }

    #[test]
    fn ctrl_shift_l_terminates_on_overlapping_occurrences_without_hanging() {
        // Selecting the *second* "aa" in "aaa" ((0,1)-(0,3)) makes the
        // target text overlap with the "aa" at (0,0)-(0,2). A search that
        // keeps wrapping until it lands exactly back on the target by
        // equality never does, since the forward scan only ever lands on
        // (0,0)-(0,2) — so the old implementation looped forever. A single
        // non-wrapping forward pass always terminates instead.
        let mut buf = VecBuffer::from_text("aaa");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::single(Selection::new(Pos::new(0, 1), Pos::new(0, 3)));

        engine.handle_key(Key::Char('l'), ctrl_shift(), &mut buf, &mut sel, &ctx);

        // The forward scan finds (0,0)-(0,2), then has no room left for a
        // second non-overlapping "aa" — so the target plus that one match.
        assert_eq!(sel.len(), 2);
        let ranges: Vec<(Pos, Pos)> = sel.iter().map(|s| (s.anchor, s.head)).collect();
        assert_eq!(
            ranges,
            vec![
                (Pos::new(0, 1), Pos::new(0, 3)),
                (Pos::new(0, 0), Pos::new(0, 2)),
            ]
        );
        // The original selection stays primary.
        assert_eq!(sel.primary_index(), 0);
    }

    #[test]
    fn ctrl_alt_down_adds_a_cursor_below_at_the_same_column() {
        let mut buf = VecBuffer::from_text("abc\nabc\nabc");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 2));

        engine.handle_key(
            Key::Named(NamedKey::Down),
            ctrl_alt(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.len(), 2);
        assert_eq!(sel.primary(), &Selection::cursor(Pos::new(1, 2)));

        engine.handle_key(
            Key::Named(NamedKey::Down),
            ctrl_alt(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.len(), 3);
        assert_eq!(sel.primary(), &Selection::cursor(Pos::new(2, 2)));

        // No fourth line — a further press is a no-op.
        engine.handle_key(
            Key::Named(NamedKey::Down),
            ctrl_alt(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.len(), 3);
    }

    #[test]
    fn ctrl_alt_up_adds_a_cursor_above_at_the_same_column() {
        let mut buf = VecBuffer::from_text("abc\nabc\nabc");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(2, 1));

        engine.handle_key(
            Key::Named(NamedKey::Up),
            ctrl_alt(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.len(), 2);
        assert_eq!(sel.primary(), &Selection::cursor(Pos::new(1, 1)));

        // Already at line 0 for the topmost cursor — a further press is a
        // no-op.
        engine.handle_key(
            Key::Named(NamedKey::Up),
            ctrl_alt(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        engine.handle_key(
            Key::Named(NamedKey::Up),
            ctrl_alt(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.len(), 3);
        engine.handle_key(
            Key::Named(NamedKey::Up),
            ctrl_alt(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.len(), 3);
    }

    #[test]
    fn escape_with_several_selections_drops_every_extra_one() {
        let mut buf = VecBuffer::from_text("foo bar foo");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));
        engine.handle_key(Key::Char('d'), ctrl(), &mut buf, &mut sel, &ctx);
        engine.handle_key(Key::Char('d'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(sel.len(), 2);

        engine.handle_key(
            Key::Named(NamedKey::Escape),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(sel.len(), 1);
        assert_eq!(
            sel.primary(),
            &Selection::new(Pos::new(0, 8), Pos::new(0, 11))
        );
    }

    #[test]
    fn multi_cursor_delete_removes_each_selection_independently() {
        // Two selections on the same line, from a Ctrl+D "add next
        // occurrence" pair — deleting both must remove each one's own text
        // without the first deletion shifting the second's own range.
        let mut buf = VecBuffer::from_text("foo bar foo");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));
        engine.handle_key(Key::Char('d'), ctrl(), &mut buf, &mut sel, &ctx);
        engine.handle_key(Key::Char('d'), ctrl(), &mut buf, &mut sel, &ctx);

        engine.handle_key(
            Key::Named(NamedKey::Backspace),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(buf.text(), " bar ");
    }

    #[test]
    fn paste_distributes_one_piece_per_cursor_when_counts_match() {
        let mut buf = VecBuffer::from_text("a\nb");
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));
        sel.push(Selection::cursor(Pos::new(1, 1)));

        engine.paste("X\nY", false, &mut buf, &mut sel);
        assert_eq!(buf.text(), "aX\nbY");
    }

    #[test]
    fn paste_repeats_the_whole_clipboard_when_counts_do_not_match() {
        let mut buf = VecBuffer::from_text("a\nb");
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));
        sel.push(Selection::cursor(Pos::new(1, 1)));

        // Two cursors, three clipboard lines: no 1:1 mapping, so each
        // cursor gets the whole text.
        engine.paste("X\nY\nZ", false, &mut buf, &mut sel);
        assert_eq!(buf.text(), "aX\nY\nZ\nbX\nY\nZ");
    }

    // ── Undo ─────────────────────────────────────────────────────────────

    /// The undo-group effects (only) each key of `keys` returns.
    fn group_effects(
        engine: &mut EditEngine,
        buf: &mut VecBuffer,
        sel: &mut Selections,
        ctx: &HostContext,
        keys: &[Key],
    ) -> Vec<Vec<Effect>> {
        keys.iter()
            .map(|key| {
                engine
                    .handle_key(key.clone(), Modifiers::default(), buf, sel, ctx)
                    .into_iter()
                    .filter(|e| matches!(e, Effect::UndoGroupBegin | Effect::UndoGroupEnd))
                    .collect()
            })
            .collect()
    }

    fn chars(text: &str) -> Vec<Key> {
        text.chars().map(Key::Char).collect()
    }

    #[test]
    fn ctrl_z_undoes_and_ctrl_y_or_ctrl_shift_z_redoes() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();
        let ctrl_shift = Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        };
        assert_eq!(
            engine.handle_key(Key::Char('z'), ctrl(), &mut buf, &mut sel, &ctx),
            vec![Effect::Undo { count: 1 }]
        );
        assert_eq!(engine.last_key_outcome(), KeyOutcome::Consumed);
        assert_eq!(
            engine.handle_key(Key::Char('y'), ctrl(), &mut buf, &mut sel, &ctx),
            vec![Effect::Redo { count: 1 }]
        );
        assert_eq!(
            engine.handle_key(Key::Char('Z'), ctrl_shift, &mut buf, &mut sel, &ctx),
            vec![Effect::Redo { count: 1 }]
        );
        assert_eq!(buf.text(), "abc");
    }

    /// macOS sends `Cmd` rather than `Ctrl` for undo/redo
    /// (`crate::macos::backend`'s `Modifiers { cmd: true }`); the engine
    /// accepts it exactly like `Ctrl`.
    #[test]
    fn cmd_z_undoes_and_cmd_y_or_cmd_shift_z_redoes() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();
        assert_eq!(
            engine.handle_key(Key::Char('z'), cmd(), &mut buf, &mut sel, &ctx),
            vec![Effect::Undo { count: 1 }]
        );
        assert_eq!(engine.last_key_outcome(), KeyOutcome::Consumed);
        assert_eq!(
            engine.handle_key(Key::Char('y'), cmd(), &mut buf, &mut sel, &ctx),
            vec![Effect::Redo { count: 1 }]
        );
        assert_eq!(
            engine.handle_key(Key::Char('Z'), cmd_shift(), &mut buf, &mut sel, &ctx),
            vec![Effect::Redo { count: 1 }]
        );
        assert_eq!(buf.text(), "abc");
    }

    /// `hello world`: one group for `hello`, a stop before the space, and
    /// ` world` continuing the space's group.
    #[test]
    fn typing_stops_before_a_first_space_but_not_after_it() {
        let mut buf = VecBuffer::from_text("");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();
        let fx = group_effects(&mut engine, &mut buf, &mut sel, &ctx, &chars("hello world"));
        let mut expected = vec![Vec::new(); 11];
        expected[0] = vec![Effect::UndoGroupBegin];
        expected[5] = vec![Effect::UndoGroupEnd, Effect::UndoGroupBegin];
        assert_eq!(fx, expected);
        assert_eq!(buf.text(), "hello world");
    }

    /// `a  b`: two spaces in a row stay one group with the space, and the
    /// word after them starts its own.
    #[test]
    fn a_word_after_consecutive_spaces_starts_a_new_group() {
        let mut buf = VecBuffer::from_text("");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();
        let fx = group_effects(&mut engine, &mut buf, &mut sel, &ctx, &chars("a  b"));
        let stop = vec![Effect::UndoGroupEnd, Effect::UndoGroupBegin];
        assert_eq!(
            fx,
            vec![vec![Effect::UndoGroupBegin], stop.clone(), vec![], stop]
        );
    }

    #[test]
    fn deleting_after_typing_and_a_non_typing_key_each_end_the_burst() {
        let mut buf = VecBuffer::from_text("");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();
        let keys = vec![
            Key::Char('a'),
            Key::Named(NamedKey::Backspace),
            Key::Named(NamedKey::Backspace),
            Key::Named(NamedKey::Left),
            Key::Char('b'),
        ];
        let stop = vec![Effect::UndoGroupEnd, Effect::UndoGroupBegin];
        assert_eq!(
            group_effects(&mut engine, &mut buf, &mut sel, &ctx, &keys),
            vec![
                vec![Effect::UndoGroupBegin],
                stop,
                vec![],
                vec![Effect::UndoGroupEnd],
                vec![Effect::UndoGroupBegin],
            ]
        );
    }

    #[test]
    fn a_host_cursor_move_ends_the_burst() {
        let mut buf = VecBuffer::from_text("");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();
        group_effects(&mut engine, &mut buf, &mut sel, &ctx, &chars("ab"));
        sel = Selections::cursor(Pos::new(0, 0));
        assert_eq!(
            group_effects(&mut engine, &mut buf, &mut sel, &ctx, &chars("c")),
            vec![vec![Effect::UndoGroupEnd, Effect::UndoGroupBegin]]
        );
    }

    #[test]
    fn a_pause_past_undo_stop_pause_ends_the_burst() {
        let mut buf = VecBuffer::from_text("");
        let mut ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();
        let stop = vec![Effect::UndoGroupEnd, Effect::UndoGroupBegin];

        ctx.undo_stop_pause = Some(Duration::ZERO);
        assert_eq!(
            group_effects(&mut engine, &mut buf, &mut sel, &ctx, &chars("ab")),
            vec![vec![Effect::UndoGroupBegin], stop]
        );

        ctx.undo_stop_pause = Some(Duration::from_secs(3600));
        assert_eq!(
            group_effects(&mut engine, &mut buf, &mut sel, &ctx, &chars("cd")),
            vec![vec![], vec![]]
        );
    }

    /// A host that calls `undo_effects_before_key` first gets the group
    /// effects from it, and none again from the `handle_key` that follows.
    #[test]
    fn undo_effects_before_key_moves_the_group_effects_ahead_of_the_edit() {
        let mut buf = VecBuffer::from_text("");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();
        let none = Modifiers::default();

        let before = engine.undo_effects_before_key(&Key::Char('a'), none, &sel, &ctx);
        assert_eq!(before, vec![Effect::UndoGroupBegin]);
        assert!(engine
            .handle_key(Key::Char('a'), none, &mut buf, &mut sel, &ctx)
            .is_empty());

        let z = Key::Char('z');
        let before = engine.undo_effects_before_key(&z, ctrl(), &sel, &ctx);
        assert_eq!(before, vec![Effect::UndoGroupEnd]);
        assert_eq!(
            engine.handle_key(z, ctrl(), &mut buf, &mut sel, &ctx),
            vec![Effect::Undo { count: 1 }]
        );
        assert!(engine.close_undo_group().is_empty());
    }

    #[test]
    fn close_undo_group_ends_an_open_burst_once() {
        let mut buf = VecBuffer::from_text("");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();
        group_effects(&mut engine, &mut buf, &mut sel, &ctx, &chars("a"));
        assert_eq!(engine.close_undo_group(), vec![Effect::UndoGroupEnd]);
        assert!(engine.close_undo_group().is_empty());
    }

    #[test]
    fn select_all_after_a_multi_cursor_edit_then_typing_does_not_panic() {
        // Regression guard: a multi-cursor edit followed by Ctrl+A then
        // typing must not leave any stale extra selection around to
        // underflow a later edit — `Ctrl+A` always rebuilds `sel` from
        // scratch as a single whole-buffer selection, so there is nothing
        // left over by the time a further key types over it.
        let mut buf = VecBuffer::from_text("foo bar foo");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));
        engine.handle_key(Key::Char('d'), ctrl(), &mut buf, &mut sel, &ctx);
        engine.handle_key(Key::Char('d'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(sel.len(), 2);

        engine.handle_key(
            Key::Char('x'),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );

        engine.handle_key(Key::Char('a'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(sel.len(), 1);

        engine.handle_key(
            Key::Char('!'),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(buf.text(), "!");
        assert_eq!(sel.len(), 1);
    }

    #[test]
    fn a_bound_key_reports_consumed() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();
        engine.handle_key(
            Key::Char('x'),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(engine.last_key_outcome(), KeyOutcome::Consumed);
    }

    #[test]
    fn ctrl_k_alone_is_pending_then_ctrl_k_ctrl_c_is_consumed() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();

        engine.handle_key(Key::Char('k'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(engine.last_key_outcome(), KeyOutcome::Pending);

        engine.handle_key(Key::Char('c'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(engine.last_key_outcome(), KeyOutcome::Consumed);
    }

    /// `Ctrl+K` followed by a key this crate has no `Ctrl+K`-chord binding
    /// for reports the whole two-key chord unhandled, for a host that
    /// implements its own `Ctrl+K`-prefixed bindings.
    #[test]
    fn ctrl_k_then_an_unbound_key_reports_unhandled_with_both_keys() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();

        engine.handle_key(Key::Char('k'), ctrl(), &mut buf, &mut sel, &ctx);
        engine.handle_key(Key::Char('z'), ctrl(), &mut buf, &mut sel, &ctx);
        assert_eq!(
            engine.last_key_outcome(),
            KeyOutcome::Unhandled(vec![(Key::Char('k'), ctrl()), (Key::Char('z'), ctrl())])
        );
        assert_eq!(buf.text(), "abc");
    }

    /// A key with no binding at all in this crate's grammar reports
    /// unhandled with just itself.
    #[test]
    fn an_unbound_named_key_reports_unhandled() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = EditEngine::new();
        let mut sel = Selections::default();

        engine.handle_key(
            Key::Named(NamedKey::F(5)),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(
            engine.last_key_outcome(),
            KeyOutcome::Unhandled(vec![(Key::Named(NamedKey::F(5)), Modifiers::default())])
        );
    }

    fn plain(engine: &mut EditEngine, key: NamedKey, buf: &mut VecBuffer, sel: &mut Selections) {
        engine.handle_key(
            Key::Named(key),
            Modifiers::default(),
            buf,
            sel,
            &HostContext::default(),
        );
    }

    #[test]
    fn tab_inserts_spaces_to_the_next_stop() {
        let mut buf = VecBuffer::from_text("ab");
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 1));
        plain(&mut engine, NamedKey::Tab, &mut buf, &mut sel);
        assert_eq!(buf.text(), "a   b");
        assert_eq!(sel.primary().head, Pos::new(0, 4));
    }

    #[test]
    fn tab_measures_the_stop_from_the_visual_column_after_a_tab() {
        let mut buf = VecBuffer::from_text("\tab");
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 2));
        plain(&mut engine, NamedKey::Tab, &mut buf, &mut sel);
        assert_eq!(buf.text(), "\ta   b");
    }

    #[test]
    fn tab_over_several_lines_indents_them_and_back_tab_outdents() {
        let mut buf = VecBuffer::from_text("a\n\nb");
        let mut engine = EditEngine::new();
        let mut sel = Selections::single(Selection::new(Pos::new(0, 0), Pos::new(2, 1)));
        plain(&mut engine, NamedKey::Tab, &mut buf, &mut sel);
        assert_eq!(buf.text(), "    a\n\n    b");
        plain(&mut engine, NamedKey::BackTab, &mut buf, &mut sel);
        assert_eq!(buf.text(), "a\n\nb");
    }

    #[test]
    fn enter_keeps_the_indent_and_indents_after_an_open_bracket() {
        let mut buf = VecBuffer::from_text("    if x {");
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 10));
        plain(&mut engine, NamedKey::Enter, &mut buf, &mut sel);
        assert_eq!(buf.text(), "    if x {\n        ");
        assert_eq!(sel.primary().head, Pos::new(1, 8));
    }

    #[test]
    fn enter_between_brackets_splits_them_over_three_lines() {
        let mut buf = VecBuffer::from_text("f(){}");
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 4));
        plain(&mut engine, NamedKey::Enter, &mut buf, &mut sel);
        assert_eq!(buf.text(), "f(){\n    \n}");
        assert_eq!(sel.primary().head, Pos::new(1, 4));
    }

    #[test]
    fn a_host_enter_rule_overrides_the_bracket_rule() {
        let mut buf = VecBuffer::from_text("    return x");
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 12));
        let mut ctx = HostContext {
            language_id: "python".to_string(),
            ..HostContext::default()
        };
        ctx.enter_rule = Some(EnterRule::new(|cx| {
            (cx.language_id == "python" && cx.before.trim_start().starts_with("return"))
                .then_some(IndentAction::Outdent)
        }));
        engine.handle_key(
            Key::Named(NamedKey::Enter),
            Modifiers::default(),
            &mut buf,
            &mut sel,
            &ctx,
        );
        assert_eq!(buf.text(), "    return x\n");
        assert_eq!(sel.primary().head, Pos::new(1, 0));
    }

    #[test]
    fn the_goal_column_survives_a_blank_line_and_clears_on_a_horizontal_move() {
        let mut buf = VecBuffer::from_text("abcdefghij\n\nabcdefghij\nabcdefghij");
        let mut engine = EditEngine::new();
        let mut sel = Selections::cursor(Pos::new(0, 8));
        plain(&mut engine, NamedKey::Down, &mut buf, &mut sel);
        assert_eq!(sel.primary().head, Pos::new(1, 0));
        plain(&mut engine, NamedKey::Down, &mut buf, &mut sel);
        assert_eq!(sel.primary().head, Pos::new(2, 8));
        plain(&mut engine, NamedKey::Left, &mut buf, &mut sel);
        plain(&mut engine, NamedKey::Up, &mut buf, &mut sel);
        plain(&mut engine, NamedKey::Up, &mut buf, &mut sel);
        // `Left` restarted the run from column 7.
        assert_eq!(sel.primary().head, Pos::new(0, 7));
        plain(&mut engine, NamedKey::Down, &mut buf, &mut sel);
        plain(&mut engine, NamedKey::Down, &mut buf, &mut sel);
        plain(&mut engine, NamedKey::Down, &mut buf, &mut sel);
        assert_eq!(sel.primary().head, Pos::new(3, 7));
    }
}

/// Property: typing the same text with N cursors active, one per line,
/// produces exactly the outcome N independent single-cursor runs would —
/// each cursor's own line ends up exactly as it would if it had been the
/// only cursor in the buffer, since none of their edits can overlap.
#[cfg(test)]
mod multicursor_typing_property {
    use proptest::prelude::*;
    use quadraui_text::VecBuffer;

    use super::{EditEngine, HostContext};
    use quadraui_text::{Key, Modifiers, Pos, Selection, Selections, TextBuffer};

    proptest! {
        #[test]
        fn n_cursors_typing_matches_n_independent_single_cursor_edits(
            lines in prop::collection::vec("[a-z]{0,6}", 1..5),
            cols in prop::collection::vec(0usize..8, 1..5),
            typed in "[a-zA-Z0-9]{1,5}",
        ) {
            let n = lines.len().min(cols.len());
            let lines: Vec<String> = lines.into_iter().take(n).collect();
            let cols: Vec<usize> = cols.into_iter().take(n).collect();
            let positions: Vec<Pos> = lines
                .iter()
                .zip(&cols)
                .enumerate()
                .map(|(i, (line, col))| Pos::new(i, (*col).min(line.chars().count())))
                .collect();
            let buffer_text = lines.join("\n");
            let ctx = HostContext::default();

            // The multi-cursor run: every position in `positions` is a
            // cursor active at once.
            let mut multi_buf = VecBuffer::from_text(&buffer_text);
            let mut sel = Selections::cursor(positions[0]);
            for pos in &positions[1..] {
                sel.push(Selection::cursor(*pos));
            }
            let mut engine = EditEngine::new();
            for ch in typed.chars() {
                engine.handle_key(Key::Char(ch), Modifiers::default(), &mut multi_buf, &mut sel, &ctx);
            }

            // N independent runs, each against its own fresh copy of the
            // buffer with just that one cursor.
            for (i, pos) in positions.iter().enumerate() {
                let mut solo_buf = VecBuffer::from_text(&buffer_text);
                let mut solo_sel = Selections::cursor(*pos);
                let mut solo_engine = EditEngine::new();
                for ch in typed.chars() {
                    solo_engine.handle_key(Key::Char(ch), Modifiers::default(), &mut solo_buf, &mut solo_sel, &ctx);
                }
                prop_assert_eq!(
                    multi_buf.line(i).map(|l| l.into_owned()),
                    solo_buf.line(i).map(|l| l.into_owned()),
                );
            }
        }
    }
}
