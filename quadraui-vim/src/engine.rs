//! [`VimEngine`]: the vim-specific pieces on top of `quadraui-text`'s
//! buffer/selection/key/effect seam — the vim [`Mode`] type, the
//! [`HostContext`] options its grammar reads, and the engine itself.
//!
//! The grammar implemented here covers Normal-mode cursor motions with
//! counts — `h`/`j`/`k`/`l` (and `<BS>`/`<Space>`/arrows), `w`/`W`/`b`/
//! `B`/`e`/`E`/`ge`/`gE`, `0`/`^`/`$`/`g_`/`|`, `f`/`F`/`t`/`T`/`;`/`,`,
//! `%` and `N%`, `(`/`)`/`{`/`}`, `gg`/`G`, `_`/`+`/`-`/`<CR>`, `x` with a
//! count, and `.` — each delegating to a pure function in
//! [`crate::motion`]. `i`/`I`/`a`/`A`/`o`/`O`/`gi`/`gI`/`R` enter
//! [`crate::insert`]'s Insert/Replace mode, which owns the grammar typed
//! there and the host hooks it reads. `d`/`y`/`c`/`g~`/`gu`/`gU`/`g?`/
//! `<`/`>`/`=` and their shortcuts route through `crate::operator`'s
//! operator-pending grammar (dispatching into `crate::operator_change`/
//! `crate::operator_case`/`crate::operator_shift_join` for the operators
//! each owns, and `crate::operator_textobj` for `i`/`a` + text object),
//! registers go through [`RegisterStore`]. `Ctrl-A`/`Ctrl-X` route through
//! [`crate::addsub`], which owns the `'nrformats'`-driven number search
//! and arithmetic. `u`/`Ctrl-R`/`U` (with a count) answer
//! [`quadraui_text::Effect::Undo`]/[`quadraui_text::Effect::Redo`] —
//! undo/redo storage itself is a host's own job
//! (`quadraui_editor::document::undo`, say); this engine only lands the
//! cursor, from `` `[ ``, before handing the effect off. `:` collects its
//! command line a key at a time (ended by
//! `<CR>`/`<Esc>`, same shape as `/`/`?`) and surfaces it verbatim as
//! [`quadraui_text::Effect::ExCommand`] on `<CR>` — this crate has no
//! ex-command grammar of its own, so `&`/`g&` surface their ex
//! equivalents (`s`, `%s//~/&`) the same way. `gd`/`gr`/`Ctrl-W`/`g@`, which this
//! crate doesn't interpret either, forward the same bare keychord as
//! [`quadraui_text::Effect::HostCommand`] instead, a different variant so
//! a host can tell `:gd<CR>` apart from a bare `gd`. A key sequence this
//! crate's own grammar has no binding for at all — `gt`, `K`, `ZZ`,
//! `gx`, `]c`, a leader key, a Lua mapping — answers
//! [`quadraui_text::KeyOutcome::Unhandled`] instead, read back through
//! [`VimEngine::last_key_outcome`] after the call.
//! [`crate::scroll`] owns the viewport-relative motions
//! (`Ctrl-D`/`Ctrl-U`/`Ctrl-F`/`Ctrl-B`/`Ctrl-E`/`Ctrl-Y`/`H`/`M`/`L`/`zt`/
//! `zz`/`zb`), reading [`HostContext::viewport_rows`] and keeping
//! [`VimEngine::scroll_top`] minimally in view of the cursor after every
//! key, the same way Vim's own redraw does.

use std::collections::VecDeque;
use std::rc::Rc;

use quadraui_text::{
    CommandId, Edit, Effect, FoldAction, Key, KeyOutcome, ModeId, Modifiers, NamedKey, Pos, Range,
    RegisterStore, Selection, Selections, TextBuffer,
};

use crate::addsub;
use crate::insert::{self, InsertState};
use crate::macros;
use crate::marks::{self, MarkTable, ShiftPos};
use crate::motion;
use crate::operator;
use crate::operator_case;
use crate::operator_change;
use crate::operator_shift_join;
use crate::operator_textobj;
use crate::register;
use crate::repeat;
use crate::scroll;

/// Vim's editing mode. `#[non_exhaustive]`: a future mode (Replace,
/// Command-line, …) is a new variant here, not a second mode-like type.
///
/// Every mode's cursor/selection state lives in [`VimEngine`]'s own
/// [`Selections`], not in `Mode` itself: Normal is a collapsed primary
/// selection, and [`Mode::Visual`] names which kind of selection
/// (character/line/block) the current anchor-to-head span is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Mode {
    Normal,
    Insert,
    /// `R`/`gR`: typing overwrites the character under the cursor instead
    /// of pushing it right, and `<BS>` restores whatever character it
    /// overwrote. `gR` additionally expands a `<Tab>` under the cursor to
    /// its full screen width before overwriting it (`:h gR`).
    Replace,
    Visual(VisualKind),
}

impl Mode {
    /// The name [`Effect::ModeChanged`] reports this mode under — the
    /// string a host reflects (status line, mode indicator) without
    /// knowing this crate's `Mode` type.
    fn name(self) -> &'static str {
        self.id().as_str()
    }

    /// The typed [`ModeId`] [`Effect::ModeChanged`] reports this mode as
    /// — [`Effect::mode_id`] on a mode change this engine emits.
    pub fn id(self) -> ModeId {
        match self {
            Mode::Normal => ModeId::Normal,
            Mode::Insert => ModeId::Insert,
            Mode::Replace => ModeId::Replace,
            Mode::Visual(VisualKind::Char) => ModeId::Visual,
            Mode::Visual(VisualKind::Line) => ModeId::VisualLine,
            Mode::Visual(VisualKind::Block) => ModeId::VisualBlock,
        }
    }
}

impl From<Mode> for ModeId {
    fn from(mode: Mode) -> Self {
        mode.id()
    }
}

impl std::fmt::Display for Mode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// Which kind of selection [`Mode::Visual`] names — vim's three Visual
/// variants, each a different interpretation of the same anchor/head
/// selection rather than a different selection shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum VisualKind {
    /// `v` — a character span.
    Char,
    /// `V` — whole lines, regardless of the anchor/head columns.
    Line,
    /// `Ctrl-V` — a rectangular column span.
    Block,
}

/// Where `z`+`t`/`z`/`b`/`<CR>`/`.`/`-` lands the cursor's line in the
/// window — the three screen rows [`crate::scroll::scroll_cursor_top`]/
/// `_center`/`_bottom` scroll to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ZLanding {
    Top,
    Center,
    Bottom,
}

/// Host hooks — fold lookup, `'autoindent'` text, abbreviations, autopairs
/// and completion — carried by [`HostContext::hooks`] as
/// `Rc<dyn HostHooks>`. A trait object can capture a host's own view,
/// buffer or abbreviation table, which a bare function pointer cannot.
/// Every method has a default, so a host overrides only the one(s) it
/// actually has state for.
pub trait HostHooks: std::fmt::Debug {
    /// The outermost *closed* fold containing `pos`, as its buffer range
    /// — for fold-aware motions (`j`/`k`, a line-wise motion skipping a
    /// closed fold) and the `z` commands that act on a closed fold
    /// (`zo`/`za`/`zA`/`zO`/`zd`/`zD`, `Ctrl-D`/`Ctrl-U`/`H`/`L` crossing
    /// one). `None` (this trait's default) means no folding.
    fn fold_query(&self, pos: Pos) -> Option<Range> {
        let _ = pos;
        None
    }

    /// The innermost *defined* fold (open or closed) containing `pos` —
    /// `zc`/`zC`/`za`/`zA` closing a fold that's currently open, which
    /// round-trips to the exact region a matching `zo`/`zf{motion}`
    /// already defined there rather than rediscovering one. `None` (this
    /// trait's default) means nothing is defined at `pos` at all.
    fn fold_def_query(&self, pos: Pos) -> Option<Range> {
        let _ = pos;
        None
    }

    /// Every closed fold containing `pos`, at every nesting level —
    /// `zv`'s "open enough folds to make this line visible": each entry
    /// becomes its own open request, since opening one wouldn't change
    /// what a second call to this same hook reports within one key's
    /// dispatch (the host hasn't carried out the first open yet). Empty
    /// (this trait's default) means nothing hides `pos`.
    fn fold_chain_at(&self, pos: Pos) -> Vec<Range> {
        let _ = pos;
        Vec::new()
    }

    /// The start line of the nearest defined fold beginning strictly
    /// after `line` (`zj`'s "move down to the start of the next fold").
    /// `None` (this trait's default) means there is no such fold.
    fn fold_next_start(&self, line: usize) -> Option<usize> {
        let _ = line;
        None
    }

    /// The end line of the nearest defined fold ending strictly before
    /// `line` (`zk`'s "move up to the end of the previous fold" — the
    /// *end*, not the start, is real Vim's own asymmetry with `zj`).
    /// `None` (this trait's default) means there is no such fold.
    fn fold_prev_end(&self, line: usize) -> Option<usize> {
        let _ = line;
        None
    }

    /// `'autoindent'`: the indent text the new line `<CR>`/`o`/`O` leaves
    /// starts with, given the text of the line it's leaving. Called only
    /// while [`HostContext::autoindent`] is on. This trait's default is
    /// [`default_autoindent`] (Vim's own `'autoindent'`, copying the
    /// leading whitespace); `None` starts the new line unindented.
    fn autoindent(&self, line: &str) -> Option<String> {
        Some(default_autoindent(line))
    }

    /// An `:iabbrev`/`:cabbrev`-style abbreviation's expansion for the
    /// word just typed, or `None` if the word isn't one. `None` (this
    /// trait's default) means no abbreviations are defined.
    fn abbrev_lookup(&self, word: &str) -> Option<String> {
        let _ = word;
        None
    }

    /// Called in Insert mode, just before a typed character would be
    /// inserted literally at `pos` — an autopairs host's own seam: it may
    /// edit `buf` itself (insert `c` plus a matching closer, or nothing at
    /// all to skip over a closer already sitting at `pos`) and report back
    /// the cursor position its edit leaves, which `crate::insert` then sets
    /// instead of inserting `c` on its own. `None` (this trait's default)
    /// means no autopairs host, or this character isn't one it cares
    /// about — `crate::insert` inserts `c` the ordinary way.
    ///
    /// Called through `HostContext::resolve_before_insert_char`, never
    /// `.`'s own replay logic: a dot-repeat of the key that triggered this
    /// hook re-dispatches the same key, which calls this hook again, live,
    /// at the new cursor — the same way a plain typed character's dot-
    /// repeat re-types it rather than replaying stored text.
    fn before_insert_char(&self, buf: &mut dyn TextBuffer, pos: Pos, c: char) -> Option<Pos> {
        let _ = (buf, pos, c);
        None
    }

    /// Called for an Insert/Replace-mode completion-trigger key (`Ctrl-N`/
    /// `Ctrl-P`/`Ctrl-X{sub}`), before this crate's own fallback of
    /// forwarding the same trigger as a bare [`quadraui_text::Effect::HostCommand`]
    /// (`"completion.next"`/`"completion.prev"`/`"completion.{sub}"`) for a
    /// host with no completion engine of its own. `trigger` names which
    /// one, in that same string form; `pos` is the cursor position the key
    /// was pressed at. A host that owns a completion engine edits `buf`
    /// directly from here and reports back the cursor position its edit
    /// leaves — landing that edit inside this keystroke's own dispatch, so
    /// `crate::repeat`'s dot-repeat records and replays it the same way
    /// it would a typed character, rather than an `Effect::HostCommand` the
    /// host would otherwise carry out asynchronously, outside this
    /// keystroke's own dot-repeat span. `None` (this trait's default) means
    /// no host completion engine; the caller then falls back to
    /// `Effect::HostCommand`, unchanged from before this hook existed.
    fn completion_trigger(&self, buf: &mut dyn TextBuffer, pos: Pos, trigger: &str) -> Option<Pos> {
        let _ = (buf, pos, trigger);
        None
    }
}

/// Host options Vim's grammar reads, named after their `:h` option.
///
/// `shiftwidth`/`shiftround`/`expandtab` are read by `<`/`>`;
/// `joinspaces` by `J`/`gJ`. They're part of this type even before a
/// grammar that reads them exists, so a host wires its options through one
/// struct once, rather than this type growing a required field (and every
/// call site) each time the grammar grows.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct HostContext {
    /// `'shiftwidth'` — spaces per indent level for `<<`/`>>`.
    pub shiftwidth: usize,
    /// `'shiftround'` — whether `<<`/`>>` round the resulting indent to the
    /// next/previous multiple of `'shiftwidth'` instead of always adding or
    /// removing exactly one.
    pub shiftround: bool,
    /// `'tabstop'` — screen width of a tab character.
    pub tabstop: usize,
    /// `'expandtab'` — whether an inserted tab becomes spaces.
    pub expandtab: bool,
    /// `'iskeyword'` — which characters a word motion (`w`, `b`, …) treats
    /// as part of a keyword, in Vim's own comma-separated spec syntax
    /// (`:h 'iskeyword'`).
    pub iskeyword: String,
    /// `'whichwrap'` — which motions wrap across a line boundary at the
    /// start/end of a line, as Vim's own comma-separated flag list
    /// (`:h 'whichwrap'`, e.g. `h`/`l` for the `h`/`l` motions).
    pub whichwrap: String,
    /// `'startofline'` — whether a line-wise jump (`gg`, `G`, `N%`, …)
    /// moves the cursor to the first non-blank column instead of keeping
    /// its remembered display column (`curswant`). `j`/`k` always keep it.
    pub startofline: bool,
    /// `'joinspaces'` — whether `J` inserts two spaces after a sentence-
    /// ending character instead of one.
    pub joinspaces: bool,
    /// Visible rows in the host's viewport, for `Ctrl-F`/`Ctrl-B`/`H`/`L`-
    /// style scroll motions.
    pub viewport_rows: usize,
    /// `'textwidth'` — the display width `gq`/`gw` reflow text to. `0`
    /// (the default) means the window width less one, capped at 79, as
    /// in Vim.
    pub textwidth: usize,
    /// Text columns of the host's window — where a wrapped line breaks
    /// onto its next screen line, and the width `gm` takes half of.
    pub window_width: usize,
    /// `'wrap'` — whether a line longer than [`Self::window_width`]
    /// continues on the screen lines below it, which the screen-line
    /// motions (`gj`/`gk`/`g0`/`g^`/`g$`/`gm`) step through. Off, every
    /// buffer line is one screen line.
    pub wrap: bool,
    /// `'linebreak'` — whether a wrapped line breaks at a word boundary
    /// rather than exactly at [`Self::window_width`]
    /// ([`crate::motion::wrap_segments`]).
    pub linebreak: bool,
    /// Display cells a (non-tab) character occupies — `2` for a wide CJK
    /// character or emoji, `1` for most others. Tabs are expanded with
    /// [`HostContext::tabstop`] instead. Read by `j`/`k`'s remembered
    /// display column and `|`, so a host whose renderer measures
    /// characters differently passes its own measure here.
    pub display_width: fn(char) -> usize,
    /// `'autoindent'` — whether the new line `<CR>`/`o`/`O` opens starts
    /// with indent text, which [`HostHooks::autoindent`] supplies
    /// ([`default_autoindent`] when [`Self::hooks`] is `None`). On by
    /// default, as in Neovim.
    pub autoindent: bool,
    /// The host's [`HostHooks`] — fold lookup, autoindent text,
    /// abbreviations, autopairs and completion. `None` (the default)
    /// behaves as every [`HostHooks`] method's own default: no folds,
    /// [`default_autoindent`], no abbreviations, no autopairs, no
    /// completion engine.
    pub hooks: Option<Rc<dyn HostHooks>>,
    /// `'nrformats'` — which numeric literal shapes `Ctrl-A`/`Ctrl-X`
    /// recognise besides plain decimal, as Vim's own comma-separated
    /// keyword list (`:h 'nrformats'`): `"bin"` for `0b`/`0B`, `"octal"`
    /// for a leading-zero run of `0`-`7` digits, `"hex"` for `0x`/`0X`,
    /// and `"alpha"` for a single ASCII letter. Unknown keywords are
    /// ignored. Neovim's own default omits `"octal"`.
    pub nrformats: Vec<String>,
    /// `'ignorecase'` — whether a search pattern matches regardless of
    /// case. Read by `/`, `?`, `n`, `N`; never by `*`/`#`/`g*`/`g#`
    /// (`:h 'smartcase'`'s "Not used ... for the commands `*`, `#` ...").
    pub ignorecase: bool,
    /// `'smartcase'` — with [`Self::ignorecase`] on, a *typed* search
    /// pattern containing an uppercase letter matches case-sensitively
    /// after all; a `\c`/`\C` in the pattern itself always overrides both.
    pub smartcase: bool,
    /// `'wrapscan'` — whether a search wraps around the start/end of the
    /// buffer instead of stopping with "no match" when the cursor is
    /// already past every match in the searched direction.
    pub wrapscan: bool,
    /// `'smarttab'` — with [`Self::softtabstop`] at `0`, an Insert-mode
    /// `<Tab>`/`<BS>` pressed while every character before the cursor on
    /// the line is blank rounds to the next/previous
    /// [`Self::shiftwidth`] stop instead of [`Self::tabstop`] (`:h
    /// 'smarttab'`: "a <Tab> in front of a line inserts blanks according
    /// to 'shiftwidth' ... a <BS> will delete a 'shiftwidth' worth of
    /// space"). Off this pair always rounds to `tabstop`/one character.
    pub smarttab: bool,
    /// `'softtabstop'` — with a non-zero value, Insert-mode `<Tab>`/`<BS>`
    /// round to this many columns instead of [`Self::tabstop`], anywhere
    /// on the line (not just the leading indent [`Self::smarttab`]
    /// covers), taking priority over `smarttab` when both would apply.
    /// `0` (the default) disables it.
    pub softtabstop: usize,
}

/// [`HostContext::display_width`]'s default: terminal cell width, with a
/// control character shown as `^X` (two cells), as Vim draws it.
pub fn default_display_width(c: char) -> usize {
    use unicode_width::UnicodeWidthChar;
    if c.is_control() {
        return 2;
    }
    c.width().unwrap_or(1)
}

/// [`HostHooks::autoindent`]'s default: Vim's own `'autoindent'`, which
/// Neovim enables out of the box — the new line starts with whatever
/// leading spaces/tabs `line` has.
pub fn default_autoindent(line: &str) -> String {
    line.chars()
        .take_while(|&c| c == ' ' || c == '\t')
        .collect()
}

impl Default for HostContext {
    /// Neovim's defaults for every option above — the corpus this crate is
    /// verified against is recorded from Neovim, whose `'startofline'` is
    /// off (Vim's is on).
    fn default() -> Self {
        Self {
            shiftwidth: 8,
            shiftround: false,
            tabstop: 8,
            expandtab: false,
            iskeyword: "@,48-57,_,192-255".to_string(),
            whichwrap: "b,s".to_string(),
            startofline: false,
            joinspaces: false,
            viewport_rows: 22,
            textwidth: 0,
            window_width: 80,
            wrap: true,
            linebreak: false,
            display_width: default_display_width,
            autoindent: true,
            hooks: None,
            nrformats: vec!["bin".to_string(), "hex".to_string()],
            ignorecase: false,
            smartcase: false,
            wrapscan: true,
            smarttab: true,
            softtabstop: 0,
        }
    }
}

impl HostContext {
    /// Whether `'whichwrap'` contains `flag`.
    pub(crate) fn wraps(&self, flag: &str) -> bool {
        self.whichwrap.split(',').any(|f| f == flag)
    }

    /// The fold (if any) containing `pos`, via [`Self::hooks`] — the
    /// single read site every fold-aware motion goes through.
    pub(crate) fn resolve_fold_query(&self, pos: Pos) -> Option<Range> {
        self.hooks.as_ref()?.fold_query(pos)
    }

    /// [`HostHooks::fold_def_query`]'s resolved value, via [`Self::hooks`].
    pub(crate) fn resolve_fold_def_query(&self, pos: Pos) -> Option<Range> {
        self.hooks.as_ref()?.fold_def_query(pos)
    }

    /// [`HostHooks::fold_chain_at`]'s resolved value, via [`Self::hooks`].
    pub(crate) fn resolve_fold_chain_at(&self, pos: Pos) -> Vec<Range> {
        self.hooks
            .as_ref()
            .map(|hooks| hooks.fold_chain_at(pos))
            .unwrap_or_default()
    }

    /// [`HostHooks::fold_next_start`]'s resolved value, via [`Self::hooks`].
    pub(crate) fn resolve_fold_next_start(&self, line: usize) -> Option<usize> {
        self.hooks.as_ref()?.fold_next_start(line)
    }

    /// [`HostHooks::fold_prev_end`]'s resolved value, via [`Self::hooks`].
    pub(crate) fn resolve_fold_prev_end(&self, line: usize) -> Option<usize> {
        self.hooks.as_ref()?.fold_prev_end(line)
    }

    /// The indent text a new line after `line` starts with: `None` while
    /// [`Self::autoindent`] is off, else [`HostHooks::autoindent`] (or
    /// [`default_autoindent`] with no hooks).
    pub(crate) fn resolve_autoindent(&self, line: &str) -> Option<String> {
        if !self.autoindent {
            return None;
        }
        match &self.hooks {
            Some(hooks) => hooks.autoindent(line),
            None => Some(default_autoindent(line)),
        }
    }

    /// An abbreviation's expansion for `word`, via [`Self::hooks`].
    pub(crate) fn resolve_abbrev_lookup(&self, word: &str) -> Option<String> {
        self.hooks.as_ref()?.abbrev_lookup(word)
    }

    /// [`HostHooks::before_insert_char`]'s resolved value, via [`Self::hooks`].
    pub(crate) fn resolve_before_insert_char(
        &self,
        buf: &mut dyn TextBuffer,
        pos: Pos,
        c: char,
    ) -> Option<Pos> {
        self.hooks.as_ref()?.before_insert_char(buf, pos, c)
    }

    /// [`HostHooks::completion_trigger`]'s resolved value, via [`Self::hooks`].
    pub(crate) fn resolve_completion_trigger(
        &self,
        buf: &mut dyn TextBuffer,
        pos: Pos,
        trigger: &str,
    ) -> Option<Pos> {
        self.hooks.as_ref()?.completion_trigger(buf, pos, trigger)
    }
}

/// The vim engine: current [`Mode`], the buffer's [`Selections`]
/// (cursor/Visual state), and the count prefix (`2` in `2x`) accumulated
/// so far.
///
/// Holds no buffer of its own — every method takes the host's
/// [`TextBuffer`] by reference, so the same engine can drive any buffer
/// implementation (the reference [`quadraui_text::VecBuffer`], a rope, …).
#[derive(Debug, Clone, PartialEq)]
pub struct VimEngine {
    pub(crate) mode: Mode,
    pub(crate) selections: Selections,
    pub(crate) pending_count: Option<usize>,
    /// The display column `j`/`k` aim for (Vim's `w_curswant`);
    /// `None` when the next vertical motion should take it from the
    /// cursor (Vim's `w_set_curswant`).
    pub(crate) curswant: Option<usize>,
    /// A multi-key command waiting for its next key.
    pending: Pending,
    /// The last `f`/`F`/`t`/`T` and its character, for `;`/`,`.
    pub(crate) last_find: Option<(motion::FindKind, char)>,
    /// The active Insert/Replace session's transient state — multi-key
    /// pending input (`Ctrl-V{char}`, `Ctrl-K{digraph}`, …), the keys typed
    /// so far (for the count-at-`<Esc>` repeat; `.`'s own repeat is a
    /// separate, generic recording — see [`crate::repeat`]), and whether an
    /// arrow key has broken it. `None` outside [`Mode::Insert`]/
    /// [`Mode::Replace`].
    pub(crate) insert: Option<InsertState>,
    /// The text inserted by the most recently *completed* Insert/Replace
    /// session — what `Ctrl-A`/`Ctrl-@` reinsert.
    pub(crate) last_inserted_text: String,
    /// Where the cursor was when Insert/Replace mode was last left (before
    /// `<Esc>`'s own leftward step) — Vim's `` `^ `` mark, what `gi` returns
    /// to.
    pub(crate) last_insert_left_pos: Option<Pos>,
    /// The last dot-repeatable command, replayed by `.` — see
    /// [`crate::repeat`].
    pub(crate) last_change: Option<repeat::LastChange>,
    /// The keystrokes of the dot-repeat candidate currently in progress
    /// (from the last neutral moment to the next) — see
    /// [`crate::repeat::record_keystroke`].
    pub(crate) dot_scratch: Vec<(Key, Modifiers)>,
    /// Whether any keystroke in [`Self::dot_scratch`] has edited the
    /// buffer yet — [`crate::repeat::record_keystroke`] only finalizes a
    /// candidate as the new [`Self::last_change`] once this is true.
    pub(crate) dot_scratch_any_change: bool,
    /// The Visual-mode extent bookkeeping for the candidate in
    /// [`Self::dot_scratch`] and for a `.` replaying one — see
    /// [`crate::repeat::VisualDot`].
    pub(crate) dot_visual: repeat::VisualDot,
    /// `"x` typed in Normal mode: the register the next command (an
    /// operator, `x`/`X`/`D`/`Y`, or `p`/`P`/`gp`/`gP`) reads/writes
    /// instead of the unnamed one. Taken (and so cleared) by whichever
    /// command consumes it, same as a count prefix.
    pub(crate) pending_register: Option<char>,
    /// `d`/`y` + `f`/`F`/`t`/`T`, waiting for the character to find —
    /// [`operator::handle_operator_find_char`]'s own pending state, kept
    /// outside [`Pending`] so it doesn't disturb the plain-motion `f`/`F`/
    /// `t`/`T` grammar [`Pending::Find`] already covers.
    pub(crate) pending_find_operator: Option<(operator::Pending, motion::FindKind, usize)>,
    /// `d`/`y` + `g`, waiting for the key that completes it (`dgg`, `dge`,
    /// `dgE`, `dg_`) — [`operator::handle_operator_g_key`]'s own pending
    /// state, kept outside [`Pending`] for the same reason as
    /// [`Self::pending_find_operator`].
    pub(crate) pending_g_operator: Option<(operator::Pending, Option<usize>)>,
    /// `d`/`y`/`c`/`g~`/`gu`/`gU`/`g?`/`<`/`>`/`=` + `i`/`a`, waiting for
    /// the text-object key that completes it (`diw`, `ci(`, `dap`, …) — the
    /// operator, whether `a` (around) rather than `i` (inner) was typed, and
    /// the combined count. [`operator_textobj::handle_operator_textobj`]'s
    /// own pending state, kept outside [`Pending`] for the same reason as
    /// [`Self::pending_find_operator`].
    pub(crate) pending_operator_textobj: Option<(operator::Pending, bool, usize)>,
    /// `d`/`y`/`c`/… + `` ` ``/`'`, waiting for the mark name that
    /// completes it (`` d`a ``, `d'a`) — `true` is `` ` `` (exclusive
    /// charwise, `:h `a`), `false` is `'` (linewise, `:h 'a`).
    /// [`operator::handle_operator_mark`]'s own pending state, kept outside
    /// [`Pending`] for the same reason as [`Self::pending_find_operator`].
    pub(crate) pending_mark_operator: Option<(operator::Pending, bool)>,
    /// This engine's own default register store, used by
    /// [`Self::handle_key`]/[`Self::handle_key_mod`] — see
    /// [`register::EngineRegisters`]'s own doc comment for when a host
    /// wants its own instead.
    registers: register::EngineRegisters,
    /// `m{a-z}`/`m{A-Z}`, the automatic marks, the pcmark and jump list
    /// (`` ` ``/`'`, `Ctrl-O`/`Ctrl-I`), and the change list (`g;`/`g,`) —
    /// see [`MarkTable`]'s own doc comment.
    pub(crate) marks: MarkTable,
    /// The last search pattern submitted by `/`, `?`, `*`, `#`, `g*` or
    /// `g#` — Vim's "last search pattern" (`:h quote/`), what `n`/`N`
    /// repeat. Empty when no search has run yet.
    pub(crate) last_search_pattern: String,
    /// The search-offset suffix (`:h search-offset`, e.g. `e+1` in
    /// `/pat/e+1`) attached to [`Self::last_search_pattern`]. Empty means
    /// no offset: land on the match's own start.
    pub(crate) last_search_offset: String,
    /// The direction [`Self::last_search_pattern`] was last searched in —
    /// `true` for `/`/`*`/`g*`, `false` for `?`/`#`/`g#`. `n` repeats this
    /// direction, `N` reverses it.
    pub(crate) last_search_forward: bool,
    /// Whether [`HostContext::smartcase`] applies to
    /// [`Self::last_search_pattern`] — `true` for a typed `/`/`?` pattern,
    /// `false` for `*`/`#`/`g*`/`g#`'s own built `\<word\>` pattern
    /// (`:h 'smartcase'`).
    pub(crate) last_search_smartcase_applies: bool,
    /// `/` or `?` waiting for the rest of its pattern, one key at a time,
    /// ended by `<CR>`/`<Esc>` — [`crate::search`]'s own pending state, kept
    /// outside [`Pending`] for the same reason as
    /// [`Self::pending_find_operator`] (and because it owns a `String` a
    /// `Copy` enum like [`Pending`] can't hold).
    pub(crate) pending_search: Option<crate::search::PendingSearch>,
    /// `:` waiting for the rest of its command line, one key at a time,
    /// ended by `<CR>`/`<Esc>` — kept outside [`Pending`] for the same
    /// reason as [`Self::pending_search`]. `<CR>` surfaces the collected
    /// text as [`Effect::HostCommand`] for a host with its own ex layer
    /// (`quadraui_editor::ex::execute_line`, say) to run; `<Esc>` discards
    /// it. A host with its own `:`-prompt widget (one that already
    /// collects the line itself) never needs this — it calls
    /// [`VimEngine::submit_command_line`] directly instead of replaying
    /// the typed keys.
    pub(crate) pending_command_line: Option<String>,
    /// `Ctrl-R` typed while [`Self::pending_command_line`] is collecting a
    /// `:` line — waiting for the register-name character to insert
    /// (`:h c_CTRL-R`), the command-line analogue of
    /// [`crate::insert::Pending::RegisterWait`]. Always `false` outside
    /// that collection.
    pub(crate) pending_command_line_register: bool,
    /// First buffer row shown in the host's viewport — Vim's `w_topline`.
    /// Moved explicitly by the scroll commands (`Ctrl-D`/`Ctrl-U`/`Ctrl-F`/
    /// `Ctrl-B`/`Ctrl-E`/`Ctrl-Y`/`zt`/`zz`/`zb`) and otherwise kept
    /// minimally in view of the cursor after every key
    /// ([`crate::scroll::clamp_scroll_top`]), the same way Vim's own
    /// redraw-before-every-command scrolls a `j`/`G`/… that walked the
    /// cursor out of the current window — see `H`/`M`/`L`, which read this
    /// field without any dedicated motion of their own having touched it.
    pub(crate) scroll_top: usize,
    /// First display column of the current line shown in the host's
    /// viewport (Vim's `w_leftcol`) — moved by `zh`/`zl`/`zH`/`zL`/`zs`/
    /// `ze`, the horizontal counterpart of [`Self::scroll_top`]. This crate
    /// has no horizontal analogue of [`crate::scroll::clamp_scroll_top`]'s
    /// implicit per-key redraw: unlike a buffer's lines, which every host
    /// shows in full, nothing here else ever requires a particular column
    /// on screen, so nothing else ever moves this field.
    pub(crate) scroll_left: usize,
    /// Vim's `'scroll'` option: the line count `Ctrl-D`/`Ctrl-U` last used
    /// (set by an explicit count, read back by a later call with none) —
    /// see [`VimEngine::effective_scroll`].
    pub(crate) remembered_scroll: Option<usize>,
    /// Where the Insert/Replace session now in progress started, captured
    /// the moment `Mode` became [`Mode::Insert`]/[`Mode::Replace`] (`i`,
    /// `a`, `A`, `o`, `O`, `c{motion}`, `R`, …) — every key after that
    /// re-records `` `[ ``/`` `] `` from just its own one-character edit
    /// ([`marks::edit_bracket_marks`]), so without this the session's own
    /// `` `[ `` would end up wherever its *last* keystroke landed instead
    /// of where it began. `None` outside an Insert/Replace session.
    pub(crate) insert_session_open: Option<Pos>,
    /// Whether the Insert/Replace session `insert_session_open` is
    /// tracking has actually edited the buffer yet — an empty session
    /// (`i<Esc>`) leaves `` `[ ``/`` `] `` exactly as whatever the last
    /// unrelated edit set them to, same as real Vim recording no change
    /// for it.
    pub(crate) insert_session_edited: bool,
    /// A multi-key Visual-mode command waiting for its next key (`f`/`g`/
    /// `"`/`r`/`m`/`` ` ``/`'`/an `i`/`a` text object) — [`crate::visual`]'s
    /// own pending state, the Visual-mode analogue of [`Pending`].
    pub(crate) visual_pending: crate::visual::Pending,
    /// Which [`VisualKind`] `gv` reselects — the kind of the most recently
    /// *left* Visual selection (`<Esc>`, an operator, toggling the same
    /// kind off). The selection's own bounds don't need a copy here: they
    /// live in `` `< ``/`` `> `` ([`MarkTable::set_visual`]), which already
    /// shift with every edit the same way every other mark does, so `gv`
    /// after a delete still reselects the right (now-shifted) span.
    pub(crate) last_visual_kind: Option<VisualKind>,
    /// A blockwise `I`/`A`/`c` session's other rows, waiting for the
    /// Insert session already open on the first one to end — the typed
    /// text (or the deleted range's replacement, for `c`) replays onto
    /// each at `<Esc>`, same column, padding a short line with spaces
    /// first (`:h v_b_I`/`:h v_b_A`). `None` outside such a session, and
    /// never touched by a plain (non-blockwise) Insert session.
    pub(crate) block_insert_rows: Option<Vec<Pos>>,
    /// Where a blockwise `I`/`A`/`c` session lands the cursor once
    /// [`Self::block_insert_rows`]'s replay finishes — always the block's
    /// *own* top-left corner, never wherever the typed text ended up
    /// (`:h v_b_I`/`:h v_b_A`/`:h v_b_c`: "the cursor is put on the first
    /// character of the block"). `None` outside such a session.
    pub(crate) block_insert_anchor: Option<Pos>,
    /// `q{reg}`'s in-progress recording — `None` outside one. See
    /// [`crate::macros::Recording`].
    pub(crate) recording: Option<macros::Recording>,
    /// The register `@@` repeats — whichever register `@{reg}`/`@@` most
    /// recently played, independent of [`Self::recording`].
    pub(crate) last_macro_register: Option<char>,
    /// Whether the most recently dispatched key failed to do anything (a
    /// `f`/`F`/`t`/`T` target not found, `j`/`k` already at the buffer's
    /// last/first line, …) — reset at the top of every key's dispatch,
    /// read back by [`crate::macros::step`] to flush the rest of
    /// [`Self::replay`] the same way Vim's own bell-on-failure flushes
    /// its typeahead.
    pub(crate) command_failed: bool,
    /// Keys a `@{reg}` or `.` still has to replay, front first — Vim's
    /// own typeahead buffer. Drained one key per
    /// [`Self::step_replay`] call; see [`crate::macros`]'s module doc.
    pub(crate) replay: VecDeque<macros::ReplayItem>,
    /// How many `@{reg}` expansions the replay started by the current
    /// typed key has run — capped by [`crate::macros`] so a
    /// self-referential macro with no failing command in it stops rather
    /// than replaying forever.
    pub(crate) replay_expansions: usize,
    /// Every key (with its modifiers) dispatched in Normal mode since the
    /// current attempt began — cleared at the start of a fresh key
    /// whenever [`Self::has_normal_pending`] was false beforehand, so it
    /// always holds exactly the keys that led to whatever
    /// [`Self::last_outcome`] this call ends up reporting. Read (cloned)
    /// into [`KeyOutcome::Unhandled`] at a dead end — `gt`'s own report
    /// names both `g` and `t`, not just `t`.
    pub(crate) normal_key_log: Vec<(Key, Modifiers)>,
    /// [`Self::last_key_outcome`]'s backing field — set at the top of
    /// every [`Self::handle_key_mod_with_registers`] call to
    /// [`KeyOutcome::Consumed`], then corrected to
    /// [`KeyOutcome::Unhandled`] by a Normal-mode dead end or to
    /// [`KeyOutcome::Pending`] once dispatch leaves something still
    /// waiting on its next key.
    pub(crate) last_outcome: KeyOutcome,
    /// This engine's own idea of which document its buffer currently is —
    /// set by [`Self::set_document_id`]. `None` is a host with only one
    /// document, or one that hasn't told this engine anything yet.
    ///
    /// A host that opens more than one file through the same engine (a
    /// jump across files keeps the same engine driving the view, only the
    /// buffer/document under it changes — `quadraui_editor::view::Editor`'s
    /// own `handle_jump`) calls [`Self::set_document_id`] every time that
    /// buffer swap happens, so a global mark (`m{A-Z}`) or jump-list entry
    /// recorded while *this* value held one document's id can be told
    /// apart, later, from one recorded while it held a different one —
    /// see [`crate::marks`]'s own module doc.
    pub(crate) document_id: Option<String>,
    /// Where the cursor sat right before each still-undoable change —
    /// pushed in [`Self::dispatch_key`] whenever a key's own effects open
    /// a fresh undo step ([`quadraui_text::Effect::UndoGroupBegin`]),
    /// popped by `u`/`U` so the cursor lands back where Vim's own `u`
    /// puts it (where it was *before* the change), not at the edit's own
    /// `` `[ `` mark (`:h undo-redo`). Each pop is pushed onto
    /// [`Self::redo_cursor_stack`] so `Ctrl-R` can return the favour.
    pub(crate) undo_cursor_stack: Vec<Pos>,
    /// [`Self::undo_cursor_stack`]'s mirror for `Ctrl-R`: where the
    /// cursor sat right before each `u`/`U` that popped it, so redoing
    /// that change lands the cursor back where it was when the undo ran.
    pub(crate) redo_cursor_stack: Vec<Pos>,
    /// `Some(edited)` while the current Insert/Replace undo step (from the
    /// session's opening, or from the arrow key that last split it) has an
    /// [`Self::undo_cursor_stack`] entry, `edited` being whether that step
    /// has changed the buffer yet. A step that ends unedited is dropped by
    /// the host, so its entry is popped too. `None` outside a session.
    pub(crate) insert_segment_entry: Option<bool>,
    /// Where the cursor sat the last time [`Self::dispatch_key`] found
    /// the engine neutral ([`repeat::is_neutral`]) — refreshed right
    /// before every key that's free to start a brand new command, kept
    /// as-is through every key that only continues one already in
    /// progress (a Visual selection's own motion, an operator's
    /// argument, an Insert session's typing, …). What
    /// [`Self::undo_cursor_stack`] records a step against, since the key
    /// that actually opens the step is often not the first one the user
    /// typed for it.
    pub(crate) cmd_start_pos: Pos,
    /// `Some` while a `@{reg}` or `.` replay is running. The host commits
    /// a whole replay as one undo step, so its replayed keys push nothing
    /// onto [`Self::undo_cursor_stack`] themselves; the replay as a whole
    /// gets one entry once it ends ([`Self::finish_replay_undo`]).
    pub(crate) replay_undo: Option<ReplayUndo>,
    /// The line `U` (`:h U`) restores/toggles — Vim's "the line where the
    /// latest change was made". Set the first time a single-line change
    /// lands on a line other than this one ([`Self::track_line_for_u`]);
    /// left alone by every further change confined to the same line,
    /// including `U`'s own edit, so a streak of changes on one line
    /// always has one baseline to restore to. `None` once nothing has
    /// changed a single line yet, or after a change that touches more
    /// than one line at once.
    pub(crate) u_line: Option<usize>,
    /// [`Self::u_line`]'s snapshot: the line's content before the streak
    /// of changes currently open on it, or — right after `U` ran — the
    /// content `U` just swapped away, so pressing `U` again toggles back
    /// to it (`:h U`'s "U acts as a toggle").
    pub(crate) u_snapshot: Option<String>,
    /// The column `U` lands the cursor on in [`Self::u_line`], captured
    /// only when [`Self::u_line`] starts tracking a new line (the cursor's
    /// column then, or `0` if the cursor wasn't on that line). Swapped with
    /// the cursor's own column by every `U` that lands on [`Self::u_line`],
    /// same as Vim's own `u_undoline` swapping `b_u_line_colnr` with
    /// `cursor.col`, so each `U` restores the column the *other* state was
    /// last left at.
    pub(crate) u_col: usize,
    /// Set by [`Self::undo_line`] for the `U` keystroke that just ran, and
    /// consumed by [`Self::dispatch_key`] to keep that `U` out of
    /// [`Self::last_change`] — Vim's own `nv_Undo` → `u_undoline()` never
    /// calls `prep_redo`, so `.` after `U` repeats the change made
    /// *before* `U`, not `U` itself.
    pub(crate) u_toggle_ran: bool,
}

/// [`VimEngine::replay_undo`]'s bookkeeping for the replay in progress.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ReplayUndo {
    /// Where the cursor sat before the replay's first change (or the
    /// Insert session it opened) — what `u` lands on for the replay's
    /// undo step.
    pub(crate) start: Option<Pos>,
    /// Whether the replay has changed the buffer since `start` was taken.
    pub(crate) changed: bool,
}

/// A Normal-mode command prefix waiting for the key that completes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pending {
    None,
    /// `g`, with the count typed before it and whichever register was
    /// named before that (`"agp`'s `a`).
    G(Option<usize>, Option<char>),
    /// `z`, with the count typed before it (used by `zh`/`zl`), waiting
    /// for `t`/`z`/`b`/`<CR>`/`.`/`-`/`h`/`l`/`H`/`L`/`s`/`e` to complete
    /// it.
    Z(Option<usize>),
    /// `Ctrl-W`, waiting for the window-command key — host-owned, same as
    /// `gd`/`gr`/`g@`.
    CtrlW,
    /// `g@`, waiting for its motion key — host-owned, forwarded verbatim
    /// since `'operatorfunc'` itself is always host-supplied.
    OperatorFunc,
    /// `f`/`F`/`t`/`T`, waiting for the character, with its count.
    Find(motion::FindKind, usize),
    /// `"`, waiting for the register-name character.
    Register,
    /// `d`/`y`/`c`/`g~`/`gu`/`gU`/`g?`/`<`/`>`/`=`, waiting for its motion.
    Operator(operator::Pending),
    /// `r`, waiting for the replacement character (or `<CR>`), with its
    /// count.
    Replace(usize),
    /// `m`, waiting for the mark-name character (`:h mark-motions`).
    Mark,
    /// `` ` `` or `'`, waiting for the mark-name character to jump to —
    /// `true` for an exact (`` ` ``) jump, `false` for a linewise (`'`)
    /// one onto the mark's line's first non-blank.
    JumpMark(bool),
    /// `q`, waiting for the register-name character (`:h q`).
    MacroRecord,
    /// `@`, waiting for the register-name character (or `@`), with the
    /// count typed before it.
    MacroPlay(usize),
    /// An unrecognised command whose own key is one of this crate's
    /// argument-taking shapes (`f`/`F`/`t`/`T`/`r`/`` ` ``/`'`/`"`/`m`/`q`/
    /// `@`) — waiting for (and discarding) that argument before cancelling,
    /// so the argument itself is never re-dispatched as a fresh command
    /// (`` d`a `` must cancel across both `` ` `` and `a`, not land on `a`
    /// as a bare "insert after cursor"). See [`is_argument_shaped_key`].
    Swallow,
    /// `Z`, typed bare — every one of real Vim's own `ZZ`/`ZQ` bindings is
    /// two keys, none completing on `Z` alone, but this crate implements
    /// neither. Waiting for the key that would complete it rather than
    /// reporting the prefix alone as unhandled, so a host sees the whole
    /// chord (`ZZ`, `ZQ`) in one [`KeyOutcome::Unhandled`] report instead
    /// of two single-key ones.
    BarePrefix(char),
    /// `[` or `]` (recorded itself), waiting for the key that completes a
    /// section (`[[`/`]]`), unmatched-bracket (`[(`/`])`/`[{`/`]}`),
    /// method-start (`[m`/`]m`) motion — [`VimEngine::handle_bracket_key`]
    /// — or an indent-adjusted put (`[p`/`[P`/`]p`/`]P`), with the count
    /// and register named before the prefix. Every other continuation
    /// (`[c`/`]c`, …) is still unimplemented, reported as one unhandled
    /// chord the same way [`Pending::BarePrefix`] reports `Z`'s.
    Bracket(char, usize, Option<char>),
}

/// Whether `c`, typed bare in Normal mode, always waits for one more key of
/// its own (`f{char}`, `m{name}`, `q{reg}`, …) regardless of whether this
/// crate implements the specific command `c` would have started. Used to
/// decide, when `c` turns up as an *unrecognised* continuation of an
/// operator's own motion, whether cancelling that operator must also
/// swallow one further key — the argument `c` would otherwise have
/// consumed — rather than leaving it to be re-dispatched as an unrelated
/// fresh command.
pub(crate) fn is_argument_shaped_key(c: char) -> bool {
    matches!(
        c,
        'f' | 'F' | 't' | 'T' | 'r' | '`' | '\'' | '"' | 'm' | 'q' | '@'
    )
}

/// Like [`is_argument_shaped_key`], but for an *unrecognised* continuation
/// of a `g`/`z` prefix specifically (`handle_g_key`/`handle_z_key`'s own
/// fallback arm) rather than an operator's motion — a narrower set, since
/// several of [`is_argument_shaped_key`]'s bare-key letters name a real
/// Vim command that's already *complete* at two keys once prefixed with
/// `g` (`gf`/`gF`, `gt`/`gT`), not a third key's worth of argument the way
/// the same letter's bare binding (`f{char}`, `t{char}`) is. Swallowing a
/// key after one of those would wrongly eat the key after `gf`/`gt`
/// instead of letting it run as its own fresh command, and would also
/// stop `gf`/`gt` ever resolving to [`KeyOutcome::Unhandled`] at the two
/// keys a host actually typed. Only the name/register-style letters kept
/// here (`` ` ``/`'` mark name, `"` register name, `m` mark name) plausibly
/// take a trailing argument the same way under a `g` prefix as they do
/// bare; `r`/`q`/`@` never reach this fallback at all, since
/// `handle_g_key` already binds `gr`/`gq`/`g@` explicitly.
pub(crate) fn is_mark_or_register_shaped(c: char) -> bool {
    matches!(c, '`' | '\'' | '"' | 'm')
}

/// Whether `key` under `mods` is the host's own keyboard-layout composing a
/// printable character — macOS Option (`ns_key_to_uievent` sends the
/// Option-composed character from `NSEvent.characters()` with `alt` set) or
/// Windows AltGr (`wm_char_to_uievent` sees it as `Ctrl`+`Alt` together,
/// read live via `GetKeyState`) — rather than a modifier chord. Every chord
/// this crate's own grammar binds is a plain ASCII letter or digit, so a
/// non-alphanumeric [`Key::Char`] held with `Alt` is typed text, not a
/// chord to swallow — unless `Cmd` is also down, since `Cmd` never composes
/// text on any backend.
pub(crate) fn is_composed_text(key: &Key, mods: Modifiers) -> bool {
    !mods.cmd && mods.alt && matches!(key, Key::Char(c) if !c.is_ascii_alphanumeric())
}

/// A typed count as the signed delta `Ctrl-A`/`Ctrl-X` and friends need —
/// a plain `as i64` cast wraps a saturated `usize::MAX` count (a 20-digit
/// typed count saturates there, see [`VimEngine::handle_key_mod`]'s digit
/// accumulation) into a negative number, so `Ctrl-A` after a huge count
/// would decrement instead of incrementing. Clamped to [`i64::MAX`] instead.
pub(crate) fn count_as_i64(count: usize) -> i64 {
    i64::try_from(count).unwrap_or(i64::MAX)
}

/// Whether `key`/`mods` is a `Ctrl`/`Alt`/`Cmd` chord with no binding of its
/// own, to be swallowed rather than reinterpreted as `key`'s own
/// bare/unmodified binding (or, in Insert/Replace mode, typed as a literal
/// character) — see [`is_composed_text`] for the one case this still lets
/// through.
pub(crate) fn is_unbound_chord(key: &Key, mods: Modifiers) -> bool {
    (mods.ctrl || mods.alt || mods.cmd) && !is_composed_text(key, mods)
}

/// The one line index every edit in `applied` is confined to, for
/// [`VimEngine::track_line_for_u`] — `None` if `applied` is empty, if any
/// single edit itself touches more than one line (an [`Edit::Insert`]
/// whose text contains `\n`, or an [`Edit::Delete`] whose range crosses a
/// line boundary), or if the edits land on more than one distinct line
/// between them.
fn single_line_touched(applied: &[(Edit, Option<marks::DeleteLineLens>)]) -> Option<usize> {
    let mut line = None;
    for (edit, _) in applied {
        let this_line = match edit {
            Edit::Insert { pos, text } => {
                if text.contains('\n') {
                    return None;
                }
                pos.line
            }
            Edit::Delete { range } => {
                if range.start.line != range.end.line {
                    return None;
                }
                range.start.line
            }
            // `Edit` is `#[non_exhaustive]`: an engine-specific variant
            // this crate doesn't construct itself has no line of its own
            // to report here.
            _ => return None,
        };
        match line {
            None => line = Some(this_line),
            Some(l) if l == this_line => {}
            Some(_) => return None,
        }
    }
    line
}

impl Default for VimEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl VimEngine {
    /// A fresh engine in Normal mode with a single cursor at `(0, 0)`.
    pub fn new() -> Self {
        Self {
            mode: Mode::Normal,
            selections: Selections::default(),
            pending_count: None,
            curswant: None,
            pending: Pending::None,
            last_find: None,
            insert: None,
            last_inserted_text: String::new(),
            last_insert_left_pos: None,
            last_change: None,
            dot_scratch: Vec::new(),
            dot_scratch_any_change: false,
            dot_visual: repeat::VisualDot::default(),
            pending_register: None,
            pending_find_operator: None,
            pending_g_operator: None,
            pending_operator_textobj: None,
            pending_mark_operator: None,
            registers: register::EngineRegisters::default(),
            marks: MarkTable::new(Pos::default()),
            last_search_pattern: String::new(),
            last_search_offset: String::new(),
            last_search_forward: true,
            last_search_smartcase_applies: false,
            pending_search: None,
            pending_command_line: None,
            pending_command_line_register: false,
            scroll_top: 0,
            scroll_left: 0,
            remembered_scroll: None,
            insert_session_open: None,
            insert_session_edited: false,
            visual_pending: crate::visual::Pending::None,
            last_visual_kind: None,
            block_insert_rows: None,
            block_insert_anchor: None,
            recording: None,
            last_macro_register: None,
            command_failed: false,
            replay: VecDeque::new(),
            replay_expansions: 0,
            normal_key_log: Vec::new(),
            last_outcome: KeyOutcome::Consumed,
            document_id: None,
            undo_cursor_stack: Vec::new(),
            redo_cursor_stack: Vec::new(),
            insert_segment_entry: None,
            cmd_start_pos: Pos::default(),
            replay_undo: None,
            u_line: None,
            u_snapshot: None,
            u_col: 0,
            u_toggle_ran: false,
        }
    }

    /// An engine already in `mode` with `selections` as its starting
    /// cursor/Visual state, no pending count.
    ///
    /// For a conformance harness replaying a corpus fixture's starting
    /// position/selection — [`VimEngine::new`]'s fixed `(0, 0)` Normal-mode
    /// cursor can't express an arbitrary starting point or an open Visual
    /// selection.
    ///
    /// Doesn't validate `selections` against any buffer: nothing here
    /// checks that `mode` and `selections` agree (a `Mode::Visual` with a
    /// collapsed, cursor-only selection is accepted) or that a position is
    /// in bounds for whatever buffer is paired with this engine later.
    pub fn from_state(mode: Mode, selections: Selections) -> Self {
        let start = selections.primary().head;
        Self {
            mode,
            selections,
            pending_count: None,
            curswant: None,
            pending: Pending::None,
            last_find: None,
            insert: None,
            last_inserted_text: String::new(),
            last_insert_left_pos: None,
            last_change: None,
            dot_scratch: Vec::new(),
            dot_scratch_any_change: false,
            dot_visual: repeat::VisualDot::default(),
            pending_register: None,
            pending_find_operator: None,
            pending_g_operator: None,
            pending_operator_textobj: None,
            pending_mark_operator: None,
            registers: register::EngineRegisters::default(),
            marks: MarkTable::new(start),
            last_search_pattern: String::new(),
            last_search_offset: String::new(),
            last_search_forward: true,
            last_search_smartcase_applies: false,
            pending_search: None,
            pending_command_line: None,
            pending_command_line_register: false,
            scroll_top: 0,
            scroll_left: 0,
            remembered_scroll: None,
            insert_session_open: None,
            insert_session_edited: false,
            visual_pending: crate::visual::Pending::None,
            last_visual_kind: None,
            block_insert_rows: None,
            block_insert_anchor: None,
            recording: None,
            last_macro_register: None,
            command_failed: false,
            replay: VecDeque::new(),
            replay_expansions: 0,
            normal_key_log: Vec::new(),
            last_outcome: KeyOutcome::Consumed,
            document_id: None,
            undo_cursor_stack: Vec::new(),
            redo_cursor_stack: Vec::new(),
            insert_segment_entry: None,
            cmd_start_pos: start,
            replay_undo: None,
            u_line: None,
            u_snapshot: None,
            u_col: 0,
            u_toggle_ran: false,
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// The current cursor/Visual-selection state. Normal mode's primary
    /// selection is always collapsed (`anchor == head`).
    pub fn selections(&self) -> &Selections {
        &self.selections
    }

    /// Overwrites the current cursor/Visual-selection state, leaving every
    /// other field (mode, pending count/chord, Insert session, `.`
    /// repeat, …) untouched — a host swapping which keymap drives a
    /// buffer at runtime hands its own externally-held [`Selections`] in
    /// here before each call, rather than rebuilding the whole engine via
    /// [`Self::from_state`] (which would also reset mode and discard an
    /// in-progress Insert session or pending count).
    pub fn set_selections(&mut self, selections: Selections) {
        self.selections = selections;
    }

    /// First buffer row this engine believes the host's viewport is
    /// showing (Vim's `w_topline`) — moved by `Ctrl-D`/`Ctrl-U`/`Ctrl-F`/
    /// `Ctrl-B`/`Ctrl-E`/`Ctrl-Y`/`zt`/`zz`/`zb` and by the implicit
    /// redraw-before-every-command clamp every other key runs through
    /// [`crate::scroll::clamp_scroll_top`]. A host that renders its own
    /// scrollable view reads this back after every key and uses it to
    /// position that view, since none of the scroll commands have any
    /// other visible effect.
    pub fn scroll_top(&self) -> usize {
        self.scroll_top
    }

    /// Overwrites [`Self::scroll_top`] — for a host whose own view can
    /// move independently of this engine (a mouse wheel, a scrollbar drag)
    /// to push the real top row back in before the next key, so `H`/`M`/
    /// `L` and the scroll commands work out their target from where the
    /// viewport actually is rather than from a stale value this engine
    /// last set itself. The next [`Self::handle_key`] clamps whatever is
    /// passed here back into view of the cursor, the same as it does to
    /// its own value on every call.
    pub fn set_scroll_top(&mut self, scroll_top: usize) {
        self.scroll_top = scroll_top;
    }

    /// First display column of the current line this engine believes the
    /// host's viewport is showing (Vim's `w_leftcol`) — moved by `zh`/`zl`/
    /// `zH`/`zL`/`zs`/`ze`. A host that renders a horizontally-scrollable
    /// view reads this back after every key, the horizontal counterpart of
    /// [`Self::scroll_top`].
    pub fn scroll_left(&self) -> usize {
        self.scroll_left
    }

    /// Overwrites [`Self::scroll_left`] — for a host whose own view can
    /// move independently of this engine (a horizontal scrollbar drag) to
    /// push the real left column back in before the next key, the
    /// horizontal counterpart of [`Self::set_scroll_top`].
    pub fn set_scroll_left(&mut self, scroll_left: usize) {
        self.scroll_left = scroll_left;
    }

    /// This engine's own idea of which document its buffer currently is —
    /// `None` for a host with only one document, or one that hasn't called
    /// [`Self::set_document_id`] yet.
    pub fn document_id(&self) -> Option<&str> {
        self.document_id.as_deref()
    }

    /// Tells this engine which document its buffer now is — a host that
    /// drives more than one document through the same engine (a cross-file
    /// jump keeps the same engine, only the document under it changes)
    /// calls this every time that happens, so a global mark (`m{A-Z}`) or
    /// jump-list entry recorded afterward is tagged with the right
    /// document, and one recorded under a *previous* `id` reads back as
    /// naming a different document than the current one — see
    /// [`crate::marks`]'s own module doc and [`Self::jump_to_mark`].
    pub fn set_document_id(&mut self, id: Option<String>) {
        self.document_id = id;
    }

    /// The count typed so far in Normal mode (`3` before `dw`, say),
    /// still waiting for the rest of the command — `None` once the key
    /// that completes (or abandons) it has run. A host showing Vim's own
    /// `'showcmd'` reads this alongside [`Self::pending_keys`].
    pub fn pending_count(&self) -> Option<usize> {
        self.pending_count
    }

    /// `"{name}` typed in Normal mode, still waiting for the command that
    /// reads/writes it (an operator, `x`/`X`/`D`/`Y`, `p`/`P`/`gp`/`gP`) —
    /// `None` once that command has run (or once an unrelated key dropped
    /// it). Part of Vim's own `'showcmd'` display alongside
    /// [`Self::pending_keys`].
    pub fn pending_register(&self) -> Option<char> {
        self.pending_register
    }

    /// The keys dispatched since the current Normal-mode command attempt
    /// began (Vim's own `'showcmd'`: the partial chord a host shows while
    /// waiting for more input, e.g. `2d` mid-`2dw`) — check
    /// [`Self::has_pending_normal_input`] first, since this is left exactly
    /// as the most recently *completed* attempt's own keys until a fresh
    /// one starts, same as [`Self::last_key_outcome`].
    pub fn pending_keys(&self) -> &[(Key, Modifiers)] {
        &self.normal_key_log
    }

    /// The register a `q{reg}` recording in progress is capturing into —
    /// uppercase when it's appending (`q{A-Z}`) rather than overwriting,
    /// the same spelling a host's own "recording @a"/"recording @A"
    /// indicator (Vim's own) would show. `None` outside a recording.
    pub fn recording_register(&self) -> Option<char> {
        self.recording.as_ref().map(macros::Recording::display_name)
    }

    /// The pattern [`Self::handle_key`]/[`Self::submit_search`] last
    /// searched for (`/`, `?`, `*`, `#`, `g*`, `g#`) — what `n`/`N` repeat,
    /// and what a host highlighting every match of the last search reads.
    /// Empty when no search has run yet.
    pub fn last_search_pattern(&self) -> &str {
        &self.last_search_pattern
    }

    /// The direction [`Self::last_search_pattern`] was last searched in —
    /// `true` for `/`/`*`/`g*`, `false` for `?`/`#`/`g#`. `n` repeats this
    /// direction, `N` reverses it.
    pub fn last_search_forward(&self) -> bool {
        self.last_search_forward
    }

    /// Whether `.` has a recorded change to repeat yet — `false` until the
    /// first buffer-changing command (or Insert/Replace session) completes.
    pub fn has_last_change(&self) -> bool {
        self.last_change.is_some()
    }

    /// Every named mark (`a`-`z`/`A`-`Z`) this engine currently holds, each
    /// with its position and the document it was set in (`None` for one
    /// set before [`Self::set_document_id`] was ever called, or by a host
    /// with only one document) — for a host's own `:marks`-style display.
    pub fn marks(&self) -> impl Iterator<Item = (char, Pos, Option<&str>)> + '_ {
        self.marks.named_entries()
    }

    /// `name`'s current position, if it's set — any mark this engine
    /// resolves (`a`-`z`/`A`-`Z`, the automatic marks, the pcmark, `^`),
    /// but not the document a global mark may carry; read
    /// [`Self::marks`] for that.
    pub fn mark(&self, name: char) -> Option<Pos> {
        self.resolve_mark(name)
    }

    /// The persistent jump list `Ctrl-O`/`Ctrl-I` walk, oldest first, each
    /// entry with the document it was recorded in (`None` the same way
    /// [`Self::marks`]'s own documents can be) — for a host's own
    /// jump-list display. [`Self::jump_list_index`] is the index into this
    /// slice the next `Ctrl-O` lands before and the next `Ctrl-I` lands
    /// after.
    pub fn jump_list(&self) -> &[(Pos, Option<String>)] {
        self.marks.jump_list_entries()
    }

    /// See [`Self::jump_list`].
    pub fn jump_list_index(&self) -> usize {
        self.marks.jump_list_index()
    }

    /// Records a jump a host made itself, outside this engine's own key
    /// handling, from `from` to `to` in [`Self::document_id`]'s document:
    /// a `/`/`?` search or `n`/`N` the host's own prompt ran, or a `:<n>`
    /// line jump from its own ex command line. Like every in-buffer jump
    /// motion, this sets the pcmark (so ` `` ` / `''` return to `from`)
    /// and, when `to` is on a different line, appends `from` to the jump
    /// list `Ctrl-O` walks.
    pub fn push_jump(&mut self, from: Pos, to: Pos) {
        self.record_jump(from, to.line);
    }

    /// `name`'s current content in this engine's own default register
    /// store (`None` when [`Self::handle_key_mod_with_registers`] is
    /// what's actually driving every key instead, since that leaves this
    /// store untouched) — for a host reading back what a yank/delete just
    /// wrote, e.g. the unnamed register (`'"'`) after `y`/`d`.
    pub fn register(&self, name: char) -> Option<(String, bool)> {
        self.registers.get_register(name)
    }

    /// Whether the key (or key sequence) the most recent
    /// [`Self::handle_key`]/[`Self::handle_key_mod`]/
    /// [`Self::handle_key_mod_with_registers`] call dispatched was consumed
    /// by a complete command, is still pending on more keys, or matched no
    /// binding in this crate's grammar at all — a host's fallback path for
    /// running its own bindings (`gt`, `K`, `ZZ`, `gx`, `]c`, a
    /// leader key, a Lua mapping, …) for exactly the keys this crate
    /// declined, rather than guessing from an empty effect list (which a
    /// recognised no-op, like `j` at the buffer's last line, also
    /// returns). `KeyOutcome::Consumed` before the first call.
    pub fn last_key_outcome(&self) -> KeyOutcome {
        self.last_outcome.clone()
    }

    /// Reports [`Self::normal_key_log`] (the keys typed since the current
    /// attempt began, in order) as this call's [`KeyOutcome::Unhandled`]
    /// result — every Normal-mode dead end in [`Self::handle_normal_key`]
    /// and its own `g`/`z`/bare-prefix continuations reach for this
    /// instead of building the sequence by hand.
    pub(crate) fn mark_unhandled(&mut self) {
        self.last_outcome = KeyOutcome::Unhandled(self.normal_key_log.clone());
    }

    /// Closes an active Insert/Replace session's undo group immediately,
    /// without the rest of a normal `<Esc>` (replaying a count/`.`'s
    /// further repeats, stripping a stale autoindent, recording
    /// the last change for `.`) — for a host abandoning this engine
    /// outright (a runtime keymap switch away from vim), not an ordinary
    /// session end. Returns `Effect::UndoGroupEnd` plus the mode's
    /// `ModeChanged` back to Normal when a session was open; an empty list
    /// outside Insert/Replace, since there's nothing to close.
    pub fn abandon_insert_session(&mut self) -> Vec<Effect> {
        if self.insert.take().is_none() {
            return Vec::new();
        }
        self.mode = Mode::Normal;
        vec![Effect::UndoGroupEnd, Effect::mode_changed(self.mode.id())]
    }

    /// Handles one key with no modifiers held — shorthand for
    /// [`VimEngine::handle_key_mod`] with [`Modifiers::default`].
    pub fn handle_key<B: TextBuffer>(
        &mut self,
        buf: &mut B,
        ctx: &HostContext,
        key: Key,
    ) -> Vec<Effect> {
        self.handle_key_mod(buf, ctx, key, Modifiers::default())
    }

    /// Handles one key, applying any resulting [`Edit`]s to `buf` and
    /// returning the [`Effect`]s the host should carry out, in order.
    /// `mods` names which modifiers were held — Insert mode's `Ctrl-W`/
    /// `Ctrl-R`/… chords need [`Modifiers::ctrl`]; every other mode in this
    /// crate's current grammar ignores it.
    ///
    /// Registers (`"a`, `"0`-`"9`, …) read/write this engine's own default
    /// store — see
    /// [`Self::handle_key_mod_with_registers`] for a host supplying its
    /// own instead (Vim's registers are global across every buffer it has
    /// open, so a host running more than one buffer through more than one
    /// `VimEngine` wanting that sharing needs this).
    pub fn handle_key_mod<B: TextBuffer>(
        &mut self,
        buf: &mut B,
        ctx: &HostContext,
        key: Key,
        mods: Modifiers,
    ) -> Vec<Effect> {
        let mut registers = std::mem::take(&mut self.registers);
        let effects = self.handle_key_mod_with_registers(buf, ctx, &mut registers, key, mods);
        self.registers = registers;
        effects
    }

    /// Like [`Self::handle_key_mod`], but reads/writes registers through
    /// `reg` instead of this engine's own default store — for a host that
    /// owns register storage above any single `VimEngine` (e.g. one
    /// `quadraui_text::RegisterStore` shared by every buffer it has open).
    ///
    /// A `@{reg}` or `.` this key completes is replayed to the end before
    /// this returns, with every replayed key's effects appended in order —
    /// so the host sees them only after the whole replay has run. A host
    /// that carries out [`Effect::Undo`]/[`Effect::Redo`]/
    /// [`Effect::ExCommand`]/[`Effect::HostCommand`] itself and needs each
    /// one done before the next replayed key runs uses
    /// [`Self::handle_key_stepped`] + [`Self::step_replay`] instead.
    pub fn handle_key_mod_with_registers<B: TextBuffer, R: RegisterStore>(
        &mut self,
        buf: &mut B,
        ctx: &HostContext,
        reg: &mut R,
        key: Key,
        mods: Modifiers,
    ) -> Vec<Effect> {
        let mut effects = self.handle_key_stepped(buf, ctx, reg, key, mods);
        while self.has_pending_replay() {
            effects.extend(self.step_replay(buf, ctx, reg));
        }
        effects
    }

    /// Like [`Self::handle_key_mod_with_registers`], but runs only the key
    /// the host typed: when that key completes a `@{reg}` or `.`, the keys
    /// it replays are queued instead of run, and [`Self::has_pending_replay`]
    /// turns true. The host then calls [`Self::step_replay`] until it turns
    /// false again, carrying out each call's effects before the next — the
    /// way an `u`, `:s/a/b/<CR>`, `=` or `Ctrl-W` inside a macro has
    /// already happened by the time the macro's next key runs, as it has in
    /// Vim. Any replay still queued from an earlier key is run to the end
    /// first (its effects lead the returned list), so a host that types
    /// ahead without stepping loses nothing.
    pub fn handle_key_stepped<B: TextBuffer, R: RegisterStore>(
        &mut self,
        buf: &mut B,
        ctx: &HostContext,
        reg: &mut R,
        key: Key,
        mods: Modifiers,
    ) -> Vec<Effect> {
        let mut effects = Vec::new();
        while self.has_pending_replay() {
            effects.extend(self.step_replay(buf, ctx, reg));
        }
        self.replay_expansions = 0;
        effects.extend(self.dispatch_key(buf, ctx, reg, key, mods, false));
        effects
    }

    /// Whether a `@{reg}` or `.` still has keys queued for
    /// [`Self::step_replay`] — see [`Self::handle_key_stepped`].
    pub fn has_pending_replay(&self) -> bool {
        !self.replay.is_empty()
    }

    /// Appends `keys` to the `q{reg}` recording in progress (if any), as
    /// though each had been typed and dispatched — for keys a host
    /// consumed itself before they reached [`Self::handle_key`] (a `:`
    /// line its own prompt widget collected, sent here as `:`, the line's
    /// characters and `<CR>`), so the recorded macro still replays them
    /// through this engine's own `:`/`/`/`?` collection. Does nothing
    /// outside a recording.
    pub fn record_keys(&mut self, keys: &[(Key, Modifiers)]) {
        for (key, mods) in keys {
            macros::record_keystroke(self, key, *mods);
        }
    }

    /// Runs the next queued replay key (expanding a nested `@{reg}` into
    /// its own keys first, when that is what comes next) and returns its
    /// effects. A key that fails (a `f{char}` with no target, `j` on the
    /// last line, …) flushes everything still queued, the way Vim's bell
    /// aborts a macro. Returns nothing once [`Self::has_pending_replay`] is
    /// false.
    pub fn step_replay<B: TextBuffer, R: RegisterStore>(
        &mut self,
        buf: &mut B,
        ctx: &HostContext,
        reg: &mut R,
    ) -> Vec<Effect> {
        match macros::next_replay_key(self, reg) {
            Some((key, mods)) => {
                let effects = self.dispatch_key(buf, ctx, reg, key, mods, true);
                if self.command_failed {
                    self.replay.clear();
                }
                if !self.has_pending_replay() {
                    self.finish_replay_undo();
                }
                effects
            }
            None => {
                self.finish_replay_undo();
                Vec::new()
            }
        }
    }

    /// Starts [`Self::replay_undo`]'s tracking when a `@{reg}`/`.` has
    /// just queued a replay and none is already being tracked (a `.` or
    /// `@{reg}` inside a macro belongs to the outer replay's undo step).
    fn start_replay_undo(&mut self) {
        if self.replay_undo.is_none() && self.has_pending_replay() {
            self.replay_undo = Some(ReplayUndo::default());
        }
    }

    /// Ends [`Self::replay_undo`]'s tracking: a replay that changed the
    /// buffer gets one [`Self::undo_cursor_stack`] entry, the same single
    /// step the host commits it as. A replay that ends inside an Insert
    /// session gets its entry regardless, since that session goes on into
    /// the same host step, and [`Self::insert_segment_entry`] picks up
    /// from there so `<Esc>` drops the entry if nothing was ever changed.
    fn finish_replay_undo(&mut self) {
        let Some(r) = self.replay_undo.take() else {
            return;
        };
        let in_insert = matches!(self.mode, Mode::Insert | Mode::Replace);
        if let Some(start) = r.start {
            if r.changed || in_insert {
                self.push_undo_cursor(start);
                if in_insert {
                    self.insert_segment_entry = Some(r.changed);
                }
            }
        }
    }

    /// Dispatches one key — typed by the host, or (`replayed`) taken off
    /// [`Self::replay`] by [`Self::step_replay`]. A replayed key is never
    /// folded into a `q{reg}` recording in progress: only the `@{reg}`/`.`
    /// keys that started the replay belong there, not what they play.
    fn dispatch_key<B: TextBuffer, R: RegisterStore>(
        &mut self,
        buf: &mut B,
        ctx: &HostContext,
        reg: &mut R,
        key: Key,
        mods: Modifiers,
        replayed: bool,
    ) -> Vec<Effect> {
        // Reset ahead of this key's own dispatch — `step_replay` reads
        // this back after each replayed keystroke to flush the rest of the
        // replay the same way Vim's own bell-on-failure does.
        self.command_failed = false;
        // Where the cursor sits right now — feeds `Self::cmd_start_pos`
        // below if this key turns out to start a fresh command.
        let pos_before_this_key = self.primary_pos();
        // The cursor's own line, before this key's dispatch can change it —
        // `Self::track_line_for_u` below reads this back as the pre-edit
        // content of whichever line this key's edits turn out to touch.
        let line_before_this_key = buf.line(pos_before_this_key.line).map(|c| c.into_owned());
        // Captured *before* dispatch, so the `q`/register-name pair that
        // starts a fresh recording (recording is still `None` for both)
        // and the `q` that stops one (dispatch below clears it before
        // the append at the bottom of this function runs) are both
        // excluded from the recorded text the same way — only a key
        // dispatched while a recording was *already* running gets
        // folded into it.
        let was_recording = !replayed && self.recording.is_some();
        // `.` queues `self.last_change`'s keys for replay
        // (`crate::repeat::take_dot_trigger`) rather than being
        // dispatched as an ordinary key below.
        if let Some(effects) = repeat::take_dot_trigger(self, &*buf, &key, mods) {
            self.start_replay_undo();
            if was_recording {
                macros::record_keystroke(self, &key, mods);
            }
            return effects;
        }
        // `@{reg}`'s completion key (the register name after a bare `@`)
        // queues the register's content for replay. `self.pending` is
        // taken (not just read) so the replayed keys start from a clean
        // prefix state, same as any other completed chord; the
        // `@`/register-name pair itself is never a dot-repeatable command
        // (`:h .` repeats the macro's *own* last change, not the `@`
        // that ran it), so whatever was accumulated for it — a count
        // prefix included — is dropped rather than left to dangle in
        // front of the macro's own fresh tracking.
        if let Pending::MacroPlay(count) = self.pending {
            self.pending = Pending::None;
            self.dot_scratch.clear();
            self.dot_scratch_any_change = false;
            if let Key::Char(name) = key {
                macros::handle_play_key(self, name, count);
            }
            self.start_replay_undo();
            if was_recording {
                macros::record_keystroke(self, &key, mods);
            }
            return Vec::new();
        }
        let dot_was_neutral = repeat::is_neutral(self);
        if dot_was_neutral {
            // This key is free to start a brand new logical command (no
            // operator/count/Visual selection/Insert session already in
            // progress) — remember where the cursor sat right now, for
            // `Self::undo_cursor_stack` below to credit to whichever key
            // in this command (possibly several keys later: a Visual
            // selection's own motions, an operator's `f`/`/` argument, …)
            // actually ends up opening the undo step.
            self.cmd_start_pos = pos_before_this_key;
        }
        // Vim's own redraw-before-every-command: keeps `scroll_top`
        // minimally in view of the cursor before this key does anything,
        // the same way a plain cursor motion (`j`, `G`, …) in real Vim
        // scrolls the window on its own without needing to know about
        // scrolling itself — `H`/`M`/`L`/`Ctrl-D`/… read `scroll_top`
        // straight off this, with no dedicated motion of their own having
        // had to touch it first.
        self.scroll_top =
            scroll::clamp_scroll_top(buf, ctx, self.scroll_top, self.primary_pos().line);
        let was_insert_like = matches!(self.mode, Mode::Insert | Mode::Replace);
        let dot_key = key.clone();
        // [`Self::last_key_outcome`]'s bookkeeping: `Consumed` is this
        // call's default, corrected below once dispatch has actually run.
        // Only Normal mode's own dispatch currently reports `Unhandled`;
        // Insert, Replace and Visual mode don't yet — not because every key
        // there is a legitimate no-op (an unbound Insert-mode `Ctrl-N`/
        // `Ctrl-X` or a Visual-mode `gc` is just as much a host-fallback
        // case as a Normal-mode one), but because that reporting hasn't
        // been added for those modes yet — [`Self::normal_key_log`] tracks
        // the running sequence only while in Normal mode, reset whenever
        // the previous call left nothing pending (a fresh attempt
        // starting, including a bare count or register prefix).
        self.last_outcome = KeyOutcome::Consumed;
        let was_normal = matches!(self.mode, Mode::Normal);
        if was_normal {
            if !self.has_normal_pending_or_prefix() {
                self.normal_key_log.clear();
            }
            self.normal_key_log.push((dot_key.clone(), mods));
        }
        let mut applied = Vec::new();
        let mut tracked = marks::TrackedBuffer::new(buf, &mut applied);
        let mut effects = match self.mode {
            Mode::Normal => self.handle_normal_key(&mut tracked, ctx, reg, key, mods),
            Mode::Insert => insert::handle_insert_key(self, &mut tracked, ctx, reg, key, mods),
            Mode::Replace => insert::handle_replace_key(self, &mut tracked, ctx, reg, key, mods),
            Mode::Visual(_) => {
                crate::visual::handle_visual_key(self, &mut tracked, ctx, reg, key, mods)
            }
        };
        if was_normal && self.has_normal_pending_or_prefix() {
            // Takes precedence over whatever `handle_normal_key` itself set:
            // still waiting on more keys always means `Pending`, regardless
            // of what the dispatch below did on its way there.
            self.last_outcome = KeyOutcome::Pending;
        }
        effects.extend(self.finish_edit_batch(buf, &applied, was_insert_like));
        self.track_line_for_u(
            &applied,
            pos_before_this_key,
            line_before_this_key.as_deref(),
        );
        // Record where the cursor sat when this key opened a fresh,
        // host-visible undo step, for `u`/`U` to land back on (see
        // [`Self::undo_cursor_stack`]'s own doc comment):
        // - entering Insert/Replace pushes [`Self::insert_session_open`]
        //   (`A` moves the cursor before the group opens);
        // - an arrow key mid-session (`insert::break_session`'s `End`+
        //   `Begin`) starts a new step at the cursor's new position;
        // - anything else pushes [`Self::cmd_start_pos`], since a Visual
        //   motion or an operator's `f`/`/` argument can move the cursor
        //   several keys before the one that opens the step.
        // A step that never changes the buffer (`i<Esc>`, `<<` on an
        // unindented line, a no-op `x`) is dropped by the host's
        // `Document::commit_group`, so it gets no entry. The `Begin` that
        // follows the `End` closing a session only continues it (blockwise
        // `I`/`A` painting the other rows), so it pushes nothing.
        let is_insert_like = matches!(self.mode, Mode::Insert | Mode::Replace);
        let begin_count = effects
            .iter()
            .filter(|e| matches!(e, Effect::UndoGroupBegin))
            .count();
        if let Some(r) = self.replay_undo.as_mut().filter(|_| replayed) {
            if r.start.is_none() {
                if !was_insert_like && is_insert_like && begin_count > 0 {
                    r.start = Some(self.insert_session_open.unwrap_or(pos_before_this_key));
                } else if !applied.is_empty() {
                    r.start = Some(self.cmd_start_pos);
                }
            }
            r.changed |= !applied.is_empty();
            if !is_insert_like {
                self.insert_segment_entry = None;
            }
        } else if !was_insert_like && is_insert_like {
            if begin_count > 0 {
                let target = self.insert_session_open.unwrap_or(pos_before_this_key);
                self.push_undo_cursor(target);
                self.insert_segment_entry = Some(!applied.is_empty());
            }
        } else if was_insert_like && is_insert_like {
            if !applied.is_empty() {
                if let Some(edited) = self.insert_segment_entry.as_mut() {
                    *edited = true;
                }
            }
            if begin_count > 0 {
                if self.insert_segment_entry == Some(false) {
                    self.undo_cursor_stack.pop();
                }
                self.push_undo_cursor(self.primary_pos());
                self.insert_segment_entry = Some(false);
            }
        } else if was_insert_like {
            if self.insert_segment_entry == Some(false) && applied.is_empty() {
                self.undo_cursor_stack.pop();
            }
            self.insert_segment_entry = None;
        } else if !applied.is_empty() {
            for _ in 0..begin_count {
                self.push_undo_cursor(self.cmd_start_pos);
            }
        }
        // Folds this keystroke into the in-progress dot-repeat candidate
        // (`crate::repeat::record_keystroke`'s own doc comment) — after
        // everything above, so a keystroke that opens or closes an Insert
        // session is recorded with the mark/block-insert bookkeeping that
        // belongs to it already applied. `U`'s own edit is excluded
        // (`Self::u_toggle_ran`, consumed here): Vim's `u_undoline` never
        // calls `prep_redo`, so `.` after `U` repeats the change from
        // before `U`, not `U` itself.
        let u_toggle_ran = std::mem::take(&mut self.u_toggle_ran);
        repeat::record_keystroke(
            self,
            &dot_key,
            mods,
            dot_was_neutral,
            !applied.is_empty() && !u_toggle_ran,
        );
        if was_recording {
            macros::record_keystroke(self, &dot_key, mods);
        }
        effects
    }

    /// Pushes `target` onto [`Self::undo_cursor_stack`] for a new change.
    /// A new change starts a new branch, so the old redo future is no
    /// longer where `Ctrl-R` would land (`:h redo`).
    fn push_undo_cursor(&mut self, target: Pos) {
        self.undo_cursor_stack.push(target);
        self.redo_cursor_stack.clear();
    }

    /// Updates [`Self::u_line`]/[`Self::u_snapshot`]/[`Self::u_col`] for
    /// `U` (`:h U`), mirroring Vim's own `u_saveline`: a single key's
    /// edits confined to one line start fresh tracking of it only the
    /// first time that line diverges from whichever one was tracked
    /// before — every further change confined to the *same* line
    /// (including `U`'s own swap, which never changes which line it
    /// tracks) leaves [`Self::u_snapshot`] untouched, so a streak of
    /// changes on one line always restores to how it looked before the
    /// streak began. `applied` empty is a no-op (nothing changed); a
    /// change not confined to one line (a join, a linewise delete/put,
    /// anything spanning more than one line) drops the tracking, since
    /// `U` has nothing left of its own to restore once that happens.
    /// `line_before_this_key` is `cursor_before.line`'s content before
    /// this key ran — the only line this can start tracking from, since
    /// it's the only one with a pre-edit snapshot on hand.
    fn track_line_for_u(
        &mut self,
        applied: &[(Edit, Option<marks::DeleteLineLens>)],
        cursor_before: Pos,
        line_before_this_key: Option<&str>,
    ) {
        if applied.is_empty() {
            return;
        }
        let Some(line) = single_line_touched(applied) else {
            self.u_line = None;
            self.u_snapshot = None;
            return;
        };
        if self.u_line == Some(line) {
            return;
        }
        if line != cursor_before.line {
            return;
        }
        self.u_line = Some(line);
        self.u_col = cursor_before.col;
        self.u_snapshot = Some(line_before_this_key.unwrap_or_default().to_string());
    }

    /// `U` (`:h U`): restores [`Self::u_line`] to [`Self::u_snapshot`],
    /// swapping in the content that was there before — then remembers
    /// what it just swapped away, so pressing `U` again toggles back to
    /// it. A bare `u` afterward undoes this edit like any other
    /// ([`Effect::UndoGroupBegin`]/[`Effect::UndoGroupEnd`] bracket it the
    /// same way `` ~ ``'s direct delete-then-reinsert does), rather than
    /// this engine asking the host to literally undo — real Vim's own `U`
    /// is itself a normal, undoable change, not a replay of `u`.
    /// A bell (`Self::command_failed`) when nothing is tracked yet, or
    /// the tracked line no longer exists.
    fn undo_line<B: TextBuffer>(&mut self, buf: &mut B) -> Vec<Effect> {
        // This `U` keystroke is never a dot-repeat candidate — consumed by
        // `Self::dispatch_key` right before it records this key, same as
        // Vim's own `u_undoline` never calling `prep_redo`.
        self.u_toggle_ran = true;
        let (Some(line), Some(before)) = (self.u_line, self.u_snapshot.clone()) else {
            self.command_failed = true;
            return Vec::new();
        };
        let Some(current) = buf.line(line).map(|c| c.into_owned()) else {
            self.command_failed = true;
            return Vec::new();
        };
        // Vim's own `u_undoline` swaps `b_u_line_colnr` with the cursor's
        // current column (only when the cursor is actually on the tracked
        // line) before landing on the old value — captured here, before
        // this edit, since the delete+insert below can move the cursor.
        let cursor_before = self.primary_pos();
        let landing_col = self.u_col;
        let mut effects = vec![Effect::UndoGroupBegin];
        let len = buf.line_len(line);
        let swapped = buf
            .apply(Edit::delete(Range::new(
                Pos::new(line, 0),
                Pos::new(line, len),
            )))
            .is_ok()
            && buf.apply(Edit::insert(Pos::new(line, 0), before)).is_ok();
        if swapped {
            self.u_snapshot = Some(current);
            if cursor_before.line == line {
                self.u_col = cursor_before.col;
            }
            self.curswant = None;
            let landing = operator::clamp_cursor_col(buf, Pos::new(line, landing_col));
            self.set_primary_cursor(landing);
        } else {
            self.command_failed = true;
        }
        effects.push(Effect::UndoGroupEnd);
        effects
    }

    /// The mark/Insert-session half of a key's bookkeeping, shared by
    /// [`Self::dispatch_key`] (one real keystroke) and
    /// [`Self::submit_search_with_registers`] (a host-owned prompt's
    /// `<CR>`, which can likewise land a pending `c` operator's motion and
    /// enter Insert). `applied` is every [`Edit`] the key just produced
    /// ([`marks::TrackedBuffer`]'s own doc comment); `was_insert_like` is
    /// whether [`Self::mode`] was [`Mode::Insert`]/[`Mode::Replace`]
    /// *before* that edit.
    ///
    /// Notes where an Insert/Replace session just opened (so `` `[ `` can
    /// be pulled back to it once the session closes), folds every edit
    /// into [`Self::marks`] (shifting marks and setting `` `[ ``/`` `] ``
    /// for the batch), and — if the session just closed — fixes up
    /// `` `[ `` and replays a blockwise Insert onto the rest of its block.
    fn finish_edit_batch<B: TextBuffer>(
        &mut self,
        buf: &mut B,
        applied: &[(Edit, Option<marks::DeleteLineLens>)],
        was_insert_like: bool,
    ) -> Vec<Effect> {
        let mut effects = Vec::new();
        let is_insert_like = matches!(self.mode, Mode::Insert | Mode::Replace);
        if !was_insert_like && is_insert_like {
            // Just entered Insert/Replace (`i`/`a`/`A`/`o`/`O`/`c{motion}`/
            // `R`/…) — note where, before any keystroke after this one can
            // move `` `[ `` to its own one-character edit instead. `o`/`O`
            // already applied this same key's own edit (the newline that
            // opens the line) before landing the cursor on it — read the
            // textual splice point straight from that edit rather than
            // `primary_pos()`'s post-landing line, since undoing it removes
            // the opened line entirely rather than shrinking it: landing
            // back on a line that no longer exists is wrong in a way no
            // post-undo column clamp alone fixes.
            self.insert_session_open = Some(
                applied
                    .first()
                    .and_then(|(edit, _)| match edit {
                        Edit::Insert { pos, .. } => Some(*pos),
                        _ => None,
                    })
                    .unwrap_or_else(|| self.primary_pos()),
            );
            self.insert_session_edited = false;
        }
        // Every edit this key produced, from whichever module made it
        // (`operator`, `insert`, …) without any of them calling back into
        // `self.marks` themselves — see `marks::TrackedBuffer`'s own doc
        // comment. `` `[ ``/`'[`/`` `] ``/`']` span the whole batch (a
        // linewise `>>` across several lines applies one `Edit` per
        // line): the first edit's own open, shifted through every edit
        // after it the same way any other mark would be, and the last
        // edit's own close.
        let mut batch_open = None;
        let mut batch_close = None;
        for (edit, lens) in applied {
            if let Some(open) = batch_open.as_mut() {
                *open = marks::shift_batch_open(edit, *open);
            }
            self.marks
                .notify_edit(edit, *lens, self.document_id.as_deref());
            let (open, close) = marks::edit_bracket_marks(edit, *lens);
            batch_open.get_or_insert(open);
            batch_close = Some(close);
        }
        if let (Some(open), Some(close)) = (batch_open, batch_close) {
            self.marks.record_edit(open, close);
            if was_insert_like || is_insert_like {
                self.insert_session_edited = true;
            }
        }
        if was_insert_like && !is_insert_like {
            // Just left Insert/Replace (`<Esc>`) — `` `[ `` has been
            // re-pointed at every keystroke's own edit since
            // `insert_session_open` was recorded; pull it back to the
            // session's actual start, same as real Vim's `` `[ `` for a
            // whole Insert session. An empty session (`i<Esc>`) never
            // edited anything, so leaves the marks it inherited alone.
            if let Some(open) = self.insert_session_open.take() {
                if self.insert_session_edited {
                    self.marks.set_bracket_open(open);
                }
            }
            // A blockwise `I`/`A`/`c` session just closed on its first
            // row — replay what it typed onto the rest of the block
            // (`crate::visual::block_insert`'s own doc comment).
            if let Some(rows) = self.block_insert_rows.take() {
                effects.extend(crate::visual::replay_block_insert(self, buf, &rows));
            }
        }
        effects
    }

    /// Folds one key a host's own prompt widget already consumed (never
    /// reaching [`Self::dispatch_key`]) into this engine's dot-repeat
    /// candidate, and into a `q{reg}` recording in progress — the same
    /// bookkeeping [`Self::dispatch_key`] runs after every key it
    /// dispatches itself, replicated here for
    /// [`Self::submit_search_with_registers`]'s synthetic `/`/`?`,
    /// pattern and `<CR>` keys so `.` and `q{reg}` see them exactly as if
    /// they had been typed through this engine's own `/`/`?` collection.
    /// `was_neutral` is [`repeat::is_neutral`] from just before this key;
    /// `did_change` is whether it actually edited the buffer.
    fn record_host_prompt_keystroke(
        &mut self,
        key: &Key,
        mods: Modifiers,
        was_recording: bool,
        was_neutral: bool,
        did_change: bool,
    ) {
        repeat::record_keystroke(self, key, mods, was_neutral, did_change);
        if was_recording {
            macros::record_keystroke(self, key, mods);
        }
    }

    /// Notifies the engine that the host applied `edit` directly to the
    /// buffer, bypassing this engine's own [`Self::handle_key_mod`] —
    /// shifts every selection and every mark this engine holds
    /// ([`MarkTable::notify_edit`]) so each still names the same logical
    /// position afterwards, through the same [`ShiftPos`] algorithm
    /// [`MarkTable::notify_edit`] shifts its own marks by.
    pub fn notify_edit(&mut self, edit: &Edit) {
        self.selections
            .map(|sel| Selection::new(edit.shift_pos(sel.anchor), edit.shift_pos(sel.head)));
        self.marks
            .notify_edit(edit, None, self.document_id.as_deref());
    }

    /// Records an undo step the host committed on its own — an ex
    /// command line it ran for [`Effect::ExCommand`], say — so `u` on that
    /// step lands the cursor on `target`, the same way it does for a step
    /// this engine opened itself ([`Self::undo_cursor_stack`]). Vim puts
    /// the cursor back where it was before the change when that was on
    /// the top changed line, and on the top changed line's first non-blank
    /// otherwise; the host knows which lines changed, so it passes the
    /// resolved position. Inside a macro or `.` replay the step joins the
    /// replay's own, so only the replay's tracking is updated. Ignored
    /// outside Normal mode, where an open Insert session already owns the
    /// step the host's edit joins.
    pub fn note_host_undo_step(&mut self, target: Pos) {
        if let Some(r) = self.replay_undo.as_mut() {
            r.start.get_or_insert(target);
            r.changed = true;
            return;
        }
        if self.mode == Mode::Normal {
            self.push_undo_cursor(target);
        }
    }

    /// Runs a search whose pattern a host's own command-line UI already
    /// collected (a `/`/`?` prompt widget that gathers its own keystrokes)
    /// instead of this engine's char-by-char `/`/`?` ([`Self::handle_key`]
    /// typed straight through, ended by `<CR>`/`<Esc>`) — the seam
    /// `quadraui::app::EditorWidget`'s own search prompt calls once the
    /// user submits. `forward` is `/` (`true`) vs `?` (`false`); `text` is
    /// everything the prompt collected after that leading delimiter,
    /// offset and all (`"bar/e+1"` for what typing `/bar/e+1<CR>` here
    /// would collect); `count` repeats the resulting jump that many times
    /// (`:h count-search`), combined with whatever count and `d`/`y`/`c`
    /// operator were already pending on this engine when the host took
    /// the keypress over (see [`Self::host_may_open_prompt`]) — a host
    /// that intercepts only the trigger key itself, leaving every digit
    /// and operator key before it to reach this engine normally, passes
    /// `1` here and still gets `d2/pat<CR>`'s combined count right;
    /// `count` is a plain multiplier on top of that for a host that
    /// tracks a count of its own instead.
    ///
    /// Registers go through this engine's own default store — see
    /// [`Self::submit_search_with_registers`] for a host supplying its
    /// own, the same split as [`Self::handle_key_mod`]/
    /// [`Self::handle_key_mod_with_registers`].
    pub fn submit_search<B: TextBuffer>(
        &mut self,
        buf: &mut B,
        ctx: &HostContext,
        text: &str,
        forward: bool,
        count: usize,
    ) -> Vec<Effect> {
        let mut registers = std::mem::take(&mut self.registers);
        let effects =
            self.submit_search_with_registers(buf, ctx, &mut registers, text, forward, count);
        self.registers = registers;
        effects
    }

    /// Like [`Self::submit_search`], but reads/writes registers through
    /// `reg` instead of this engine's own default store — what a pending
    /// `d`/`y`/`c` operator's own register write (`d/pat<CR>` shifting the
    /// numbered register, same as any other delete) needs to land in a
    /// host-shared store (`quadraui_editor::keymap::VimKeymap`'s own
    /// `Keymap::submit_prompt`), the same reason
    /// [`Self::handle_key_mod_with_registers`] exists alongside
    /// [`Self::handle_key_mod`].
    pub fn submit_search_with_registers<B: TextBuffer, R: RegisterStore>(
        &mut self,
        buf: &mut B,
        ctx: &HostContext,
        reg: &mut R,
        text: &str,
        forward: bool,
        count: usize,
    ) -> Vec<Effect> {
        let was_recording = self.recording.is_some();
        let mods = Modifiers::default();
        // The trigger and every typed character, buffered into the
        // dot-repeat candidate and a `q{reg}` recording in progress exactly
        // as this engine's own key-by-key `/`/`?` collection would have —
        // nothing about `self.pending`/`self.pending_count` changes until
        // the `<CR>` below actually submits, so [`repeat::is_neutral`]
        // reads the same "still mid-command" state on every one of these
        // keys that it would for a typed `d`/`/`/pattern still waiting on
        // its own `<CR>`.
        let trigger = Key::Char(if forward { '/' } else { '?' });
        let was_neutral = repeat::is_neutral(self);
        self.record_host_prompt_keystroke(&trigger, mods, was_recording, was_neutral, false);
        for c in text.chars() {
            let was_neutral = repeat::is_neutral(self);
            self.record_host_prompt_keystroke(
                &Key::Char(c),
                mods,
                was_recording,
                was_neutral,
                false,
            );
        }

        // Whatever count and operator were still pending when the host
        // took the trigger key over instead of forwarding it here (see
        // `Self::host_may_open_prompt`) — `take`n the same way this
        // engine's own key dispatch always does before running a command,
        // so neither is left stuck pending for whatever key the host
        // forwards next. Captured before either is taken, the same point
        // a real `<CR>` keystroke would capture it at.
        let was_neutral = repeat::is_neutral(self);
        let was_insert_like = matches!(self.mode, Mode::Insert | Mode::Replace);
        let motion_count = self.pending_count.take();
        let operator = match std::mem::replace(&mut self.pending, Pending::None) {
            Pending::Operator(op) => Some(op),
            other => {
                self.pending = other;
                None
            }
        };
        let combined =
            operator::combine_counts(operator.as_ref().and_then(|op| op.count), motion_count)
                .saturating_mul(count.max(1));
        let pending = match operator {
            Some(op) => {
                crate::search::PendingSearch::for_operator_with_text(forward, text, op, combined)
            }
            None => crate::search::PendingSearch::with_text(forward, text, combined),
        };

        // Routed through `TrackedBuffer` the same way `Self::dispatch_key`
        // routes every real keystroke, so the operator's edit (if any)
        // shifts `self.marks` and opens an Insert session (`c/pat<CR>`)
        // the same way a `c{motion}` typed straight through would.
        let mut applied = Vec::new();
        let mut tracked = marks::TrackedBuffer::new(buf, &mut applied);
        let mut effects = crate::search::submit(self, &mut tracked, ctx, reg, pending);
        effects.extend(self.finish_edit_batch(buf, &applied, was_insert_like));
        if !applied.is_empty() {
            // No pre-edit snapshot of whichever line(s) this submission
            // touched is available here (unlike `Self::dispatch_key`'s own
            // keystroke-by-keystroke tracking), so `U` can't safely target
            // it — drops whatever was tracked before instead of risking a
            // stale target.
            self.u_line = None;
            self.u_snapshot = None;
        }

        self.record_host_prompt_keystroke(
            &Key::Named(NamedKey::Enter),
            mods,
            was_recording,
            was_neutral,
            !applied.is_empty(),
        );
        effects
    }

    /// `:`'s own `<CR>`: surfaces `line` (the text typed after `:`, no
    /// leading colon) verbatim as [`Effect::ExCommand`] for a host with its
    /// own ex layer (`quadraui_editor::ex::execute_line`, say) to parse and
    /// run — this crate has no ex-command grammar of its own (`:s`, `:g`,
    /// `:set`, … are a host's job). Deliberately a different variant from
    /// [`Effect::HostCommand`] (`=`'s reindent, `gd`/`gr`/`Ctrl-W`/`g@`'s
    /// bare-key forwards): `:gd<CR>` is ex syntax that happens to name a
    /// command `gd`, not the same thing as the single `gd` keychord, and a
    /// host matching on the effect's own variant can tell them apart. Also
    /// callable directly by a host whose own `:`-prompt widget already
    /// collected the line itself, instead of replaying it key by key
    /// through [`Self::handle_key`].
    ///
    /// Drops any count or named register still pending on this engine the
    /// same way this engine's own `:` key dispatch always does — neither
    /// composes with an ex command line. `:` never composes with a
    /// pending `d`/`y`/`c` operator either (real Vim cancels it the same
    /// way an unbound key would), so [`Self::host_may_open_prompt`] never
    /// lets a host take `:` over while one is still waiting; this clears
    /// it anyway rather than leaving it stuck if a host does.
    pub fn submit_command_line(&mut self, line: &str) -> Vec<Effect> {
        self.pending_count = None;
        self.pending_register = None;
        self.pending = Pending::None;
        vec![Effect::ExCommand(line.to_string())]
    }

    /// Whether the host may take `trigger` (`:`, `/` or `?`) over the
    /// instant it's pressed — opening its own prompt widget instead of
    /// letting this engine collect the line itself a key at a time
    /// ([`Self::handle_key`]'s own `pending_search`/`pending_command_line`,
    /// ended by `<CR>`/`<Esc>`) — and, once the host's widget hands the
    /// finished line back, calling [`Self::submit_search`]/
    /// [`Self::submit_search_with_registers`]/[`Self::submit_command_line`]
    /// rather than replaying it key by key.
    ///
    /// `true` exactly when intercepting `trigger` here instead would not
    /// eat a key this engine is already waiting on for an unrelated
    /// reason — every other multi-key chord in Normal mode (`r`'s
    /// replacement character, `f`/`t`'s find target, `` ` ``/`'`/`"`/`m`/
    /// `q`/`@`'s name, a `g`/`z` prefix, an operator's own `f`/`g`/`i`/`a`
    /// continuation) must still see its own next key land on it rather
    /// than open a prompt. A `d`/`y`/`c` operator waiting for its own
    /// motion is the one exception for `/`/`?` (not `:`, which real Vim
    /// doesn't compose an operator with — see [`Self::submit_command_line`]'s
    /// own note): a host that takes `/`/`?` over there must pass that
    /// same operator back out once it submits, which
    /// [`Self::submit_search`]/[`Self::submit_search_with_registers`] do
    /// on their own by reading this engine's still-pending operator, so
    /// the host needs nothing more from this method than the `bool`
    /// itself. A host that takes the keypress over and then abandons the
    /// prompt without submitting (`<Esc>` on its own widget) calls
    /// [`Self::cancel_prompt`] to drop that operator and count cleanly,
    /// the same way this engine's own `<Esc>` on `pending_search` does.
    ///
    /// Outside [`Mode::Normal`] (Visual's own `/`/`?`, Insert/Replace,
    /// which have no `:`/`/`/`?` of their own), always `false`: this
    /// engine still collects those itself.
    pub fn host_may_open_prompt(&self, trigger: char) -> bool {
        if !matches!(self.mode, Mode::Normal) {
            return false;
        }
        if self.pending_find_operator.is_some()
            || self.pending_g_operator.is_some()
            || self.pending_operator_textobj.is_some()
            || self.pending_mark_operator.is_some()
            || self.pending_search.is_some()
            || self.pending_command_line.is_some()
        {
            return false;
        }
        match &self.pending {
            Pending::None => true,
            Pending::Operator(_) => trigger != ':',
            _ => false,
        }
    }

    /// Drops a `d`/`y`/`c` operator and count still pending on this engine
    /// from before a host took a `/`/`?` keypress over (see
    /// [`Self::host_may_open_prompt`]), for a host that abandons its own
    /// prompt widget without submitting (`<Esc>`) instead of calling
    /// [`Self::submit_search`] — the same clean cancel a plain `<Esc>` on
    /// this engine's own key-by-key `pending_search` collection gives.
    ///
    /// Also drops whatever the operator's own keystrokes buffered into the
    /// dot-repeat candidate ([`Self::dot_scratch`]) and the running
    /// Normal-mode log ([`Self::normal_key_log`]), the same way dispatching
    /// a real `<Esc>` on a pending operator would: an abandoned `d` must
    /// not leave `d` sitting in either, ready to be stitched onto whatever
    /// unrelated key the host forwards next.
    pub fn cancel_prompt(&mut self) {
        self.pending = Pending::None;
        self.pending_count = None;
        self.dot_scratch.clear();
        self.dot_scratch_any_change = false;
        self.normal_key_log.clear();
    }

    pub(crate) fn primary_pos(&self) -> Pos {
        self.selections.primary().head
    }

    /// Lands the cursor/Visual head at `pos`: a plain collapsed cursor in
    /// every mode but [`Mode::Visual`], where it instead moves `head`
    /// alone, keeping `anchor` where Visual mode was entered — every
    /// motion in this module (`move_to`, `move_v`, `line_jump_to`, …)
    /// bottoms out here, so [`crate::visual`]'s own key dispatch reuses
    /// them unchanged for Visual mode's motions instead of re-deriving
    /// cursor placement itself; only an operator or an explicit mode exit
    /// (which this module and [`crate::visual`] both always do before
    /// calling anything that lands a cursor through here) ever calls this
    /// while leaving Visual mode, so the two behaviours never collide on
    /// the same keystroke.
    pub(crate) fn set_primary_cursor(&mut self, pos: Pos) {
        if let Mode::Visual(_) = self.mode {
            let anchor = self.selections.primary().anchor;
            self.selections = Selections::single(Selection::new(anchor, pos));
        } else {
            self.selections = Selections::cursor(pos);
        }
    }

    /// Swallows the next key without acting on it, then cancels cleanly —
    /// [`crate::operator::handle_operator_motion`]'s own unrecognised-motion
    /// arm reaches for this when the motion key it just saw is itself one
    /// of [`is_argument_shaped_key`]'s shapes, so the whole `{op}{char}
    /// {arg}` attempt is discarded together instead of leaving `{arg}` to
    /// be re-dispatched as an unrelated fresh command.
    pub(crate) fn request_argument_swallow(&mut self) {
        self.pending = Pending::Swallow;
    }

    /// Whether a Normal-mode multi-key command (`f`, `g`, `"`, an operator
    /// waiting for its motion, …) is still waiting for its next key — what
    /// `Ctrl-O{cmd}`'s one-shot Normal dispatch checks to know a command
    /// hasn't finished yet.
    pub(crate) fn has_normal_pending(&self) -> bool {
        self.pending != Pending::None
            || self.pending_find_operator.is_some()
            || self.pending_g_operator.is_some()
            || self.pending_operator_textobj.is_some()
            || self.pending_mark_operator.is_some()
            || self.pending_search.is_some()
            || self.pending_command_line.is_some()
    }

    /// Like [`Self::has_normal_pending`], but also true for a count
    /// (`3`) or register name (`"a`) already typed on their own, with
    /// nothing else pending yet — what
    /// [`Self::handle_key_mod_with_registers`]'s own `normal_key_log`/
    /// `last_outcome` bookkeeping checks, so a bare count or register
    /// prefix is neither reported `Consumed` on its own (it is still
    /// waiting for the rest of the command) nor dropped from the log
    /// before the key that completes the command arrives (`3gt`, `"aK`).
    pub(crate) fn has_normal_pending_or_prefix(&self) -> bool {
        self.has_normal_pending() || self.pending_count.is_some() || self.pending_register.is_some()
    }

    /// Whether the next key would continue an in-progress command rather
    /// than start a fresh one: a pending `f`/`g`/`:` chord
    /// (`has_normal_pending`) or a count prefix already typed (`3` before
    /// `u`) in Normal mode, or (in Visual mode) a pending `f`/`r`/`i`/`a`/
    /// `g` chord of its own (`engine.visual_pending`, `crate::visual::
    /// Pending`) or a count typed before it. A host driving this engine
    /// through a key or two of its own, outside [`Self::handle_key_mod`] —
    /// one that intercepts specific keys before offering them to this
    /// engine — checks this first: intercepting a key the engine was still
    /// waiting on (the `u` in `fu`, the `u` after a bare `3`, or the `j` in
    /// `vfj` meant as `f`'s own target) would both discard the pending
    /// state and eat the key the engine needed next.
    pub fn has_pending_normal_input(&self) -> bool {
        if matches!(self.mode, Mode::Visual(_)) {
            return self.visual_pending != crate::visual::Pending::None
                || self.pending_search.is_some()
                || self.pending_count.is_some();
        }
        self.has_normal_pending() || self.pending_count.is_some()
    }

    pub(crate) fn handle_normal_key<B: TextBuffer, R: RegisterStore>(
        &mut self,
        buf: &mut B,
        ctx: &HostContext,
        reg: &mut R,
        key: Key,
        mods: Modifiers,
    ) -> Vec<Effect> {
        // Like the three chords below, `/`/`?` collecting their pattern
        // waits on its own key regardless of `self.pending` — kept outside
        // it so it doesn't disturb the plain-motion `f`/`g` grammar.
        if let Some(pending) = self.pending_search.take() {
            return crate::search::handle_pending_search_key(self, buf, ctx, reg, pending, key);
        }

        // `:` collecting its command line, same shape as the search chord
        // above: every key but `<CR>`/`<Esc>` is swallowed into the typed
        // text rather than dispatched as a fresh Normal-mode command, so a
        // `:`-command's own text (`:set ts=8<CR>`'s `s`, say) can never
        // collide with an unrelated Normal-mode command of the same
        // letter.
        if let Some(mut line) = self.pending_command_line.take() {
            // `Ctrl-R{reg}` (`:h c_CTRL-R`): the key right after it names
            // the register whose content is inserted into the line, read
            // through `reg` — the same store a Normal-mode `p` and Insert's
            // own `Ctrl-R` read.
            if self.pending_command_line_register {
                self.pending_command_line_register = false;
                if let Key::Char(name) = key {
                    if let Some((text, _)) =
                        register::read_shaped(reg, name, &self.last_inserted_text)
                    {
                        line.push_str(&text);
                    }
                }
                self.pending_command_line = Some(line);
                return Vec::new();
            }
            match key {
                Key::Named(NamedKey::Enter) => return self.submit_command_line(&line),
                Key::Named(NamedKey::Escape) => {}
                Key::Named(NamedKey::Backspace) => {
                    if line.pop().is_some() {
                        self.pending_command_line = Some(line);
                    }
                }
                Key::Char('r') if mods.ctrl => {
                    self.pending_command_line_register = true;
                    self.pending_command_line = Some(line);
                }
                Key::Char(c) => {
                    line.push(c);
                    self.pending_command_line = Some(line);
                }
                _ => self.pending_command_line = Some(line),
            }
            return Vec::new();
        }

        // These three chords each wait on their own key regardless of
        // whatever `self.pending` is doing — kept outside it so they don't
        // disturb the plain-motion `f`/`g` grammar below. None of their own
        // continuations has a `Ctrl`/`Alt`/`Cmd` chord of its own either
        // (`df<C-w>` must not run `df` against the letter `w`, `di<C-w>`
        // must not select the inner-word object `w` names) — an unbound
        // chord here cancels the operator the same way it does below.
        if let Some((pending, kind, count)) = self.pending_find_operator.take() {
            if is_unbound_chord(&key, mods) {
                self.mark_unhandled();
                return Vec::new();
            }
            return operator::handle_operator_find_char(
                self, buf, ctx, reg, pending, kind, count, key,
            );
        }
        if let Some((pending, count)) = self.pending_g_operator.take() {
            if is_unbound_chord(&key, mods) {
                self.mark_unhandled();
                return Vec::new();
            }
            return operator::handle_operator_g_key(self, buf, ctx, reg, pending, count, key);
        }
        if let Some((pending, around, count)) = self.pending_operator_textobj.take() {
            if is_unbound_chord(&key, mods) {
                self.mark_unhandled();
                return Vec::new();
            }
            return operator_textobj::handle_operator_textobj(
                self, buf, ctx, reg, pending, around, count, key,
            );
        }
        if let Some((pending, exact)) = self.pending_mark_operator.take() {
            if is_unbound_chord(&key, mods) {
                self.mark_unhandled();
                return Vec::new();
            }
            return operator::handle_operator_mark(self, buf, ctx, reg, pending, exact, key);
        }

        // A count typed after an operator (`2` in `d2w`, the second `2` in
        // `2d2w`) accumulates the same way a leading count does, without
        // consuming the operator still waiting for its motion.
        if matches!(self.pending, Pending::Operator(_)) {
            if let Key::Char(c) = key {
                if c.is_ascii_digit() && (c != '0' || self.pending_count.is_some()) {
                    let digit = (c as u8 - b'0') as usize;
                    self.pending_count = Some(
                        self.pending_count
                            .unwrap_or(0)
                            .saturating_mul(10)
                            .saturating_add(digit),
                    );
                    return Vec::new();
                }
            }
        }

        match std::mem::replace(&mut self.pending, Pending::None) {
            Pending::None => {}
            Pending::Find(kind, count) => {
                // An unbound `Ctrl`/`Alt`/`Cmd` chord cancels `f`/`F`/`t`/
                // `T` the same way it cancels every other pending below,
                // rather than running `find_char` against the chord's bare
                // letter (`f<C-c>` must not search for `c`).
                if is_unbound_chord(&key, mods) {
                    self.mark_unhandled();
                    return Vec::new();
                }
                if let Key::Char(target) = key {
                    self.last_find = Some((kind, target));
                    let pos = self.primary_pos();
                    match motion::find_char(buf, pos, kind, target, count, false) {
                        Some(to) => self.move_to(to),
                        // Target not found — Vim's own bell-on-failure, read
                        // back by a macro replay to abort (`crate::macros`).
                        None => self.command_failed = true,
                    }
                }
                return Vec::new();
            }
            Pending::G(count, register) => {
                // A `Ctrl`/`Alt`/`Cmd` chord has no binding of its own after
                // a `g` prefix (`:h g_CTRL-A`'s Visual-only addsub isn't
                // reachable from here) — cancel the whole `g{chord}` rather
                // than letting `handle_g_key` match the chord's bare letter
                // as if the modifier had never been held.
                if is_unbound_chord(&key, mods) {
                    self.mark_unhandled();
                    return Vec::new();
                }
                return self.handle_g_key(buf, ctx, reg, key, count, register);
            }
            Pending::Z(z_count) => {
                if is_unbound_chord(&key, mods) {
                    self.mark_unhandled();
                    return Vec::new();
                }
                return self.handle_z_key(buf, ctx, key, z_count);
            }
            Pending::Swallow => {
                // An unrecognised argument-shaped continuation (`` d`a ``,
                // `gfx`, …): the whole chord this crate declined, not just
                // the swallowed argument, is what a host needs to run its
                // own binding for.
                self.mark_unhandled();
                return Vec::new();
            }
            Pending::BarePrefix(_) => {
                // `Z` followed by anything: this crate implements no
                // completion for it, so the whole 2-key chord is unhandled
                // regardless of what follows.
                self.mark_unhandled();
                return Vec::new();
            }
            Pending::Bracket(first, count, register) => {
                if is_unbound_chord(&key, mods) {
                    self.mark_unhandled();
                    return Vec::new();
                }
                if let Key::Char('p' | 'P') = key {
                    // `[p`/`[P`/`]p`/`]P`: indent-adjusted put — `:h ]p`.
                    // Only `]p` behaves like plain `p` (after the cursor);
                    // `[p`, `]P` and `[P` all behave like plain `P`
                    // (before the cursor) — `:h ]P`'s "Like "P", but
                    // adjust the indent to current line" groups those
                    // three together.
                    let side = if first == ']' && key == Key::Char('p') {
                        operator::PutSide::After
                    } else {
                        operator::PutSide::Before
                    };
                    return operator::put_indent_adjusted(
                        self, buf, ctx, reg, count, register, side,
                    );
                }
                if let Key::Char(second) = key {
                    return self.handle_bracket_key(buf, ctx, first, second, count);
                }
                self.mark_unhandled();
                return Vec::new();
            }
            Pending::CtrlW => {
                if is_unbound_chord(&key, mods) {
                    self.mark_unhandled();
                    return Vec::new();
                }
                if let Key::Char(c) = key {
                    return vec![Effect::host_command(CommandId::WINDOW, vec![c.to_string()])];
                }
                return Vec::new();
            }
            Pending::OperatorFunc => {
                if is_unbound_chord(&key, mods) {
                    self.mark_unhandled();
                    return Vec::new();
                }
                if let Key::Char(c) = key {
                    return vec![Effect::host_command(
                        CommandId::OPERATOR_FUNC,
                        vec![c.to_string()],
                    )];
                }
                return Vec::new();
            }
            Pending::Register => {
                if is_unbound_chord(&key, mods) {
                    self.mark_unhandled();
                    return Vec::new();
                }
                if let Key::Char(c) = key {
                    // `"=` (the expression register) needs a value this
                    // crate can evaluate, which it has no evaluator for —
                    // surfaced as a message rather than silently cancelling
                    // the prefix the way an unimplemented register name
                    // does below.
                    if c == '=' {
                        return vec![Effect::Message(
                            "no expression evaluator; \"= is not supported".to_string(),
                        )];
                    }
                    if register::is_valid_name(c) {
                        self.pending_register = Some(c);
                    }
                }
                return Vec::new();
            }
            Pending::Operator(pending) => {
                // `v`/`V`/`Ctrl-V` force the still-pending operator's
                // motion type (`:h o_v`) rather than naming a motion of
                // their own — the operator stays pending with the force
                // recorded on it, so it reaches every motion the motion
                // table resolves, counts and continuations included. Checked
                // ahead of the `Ctrl`/`Alt`/`Cmd` cancellation below, since
                // `Ctrl-V` is this grammar's one bound chord.
                if key == Key::Char('v') && mods.ctrl {
                    self.pending = Pending::Operator(pending.forced(operator::Force::Block));
                    return Vec::new();
                }
                if !is_unbound_chord(&key, mods) {
                    if key == Key::Char('v') {
                        self.pending = Pending::Operator(pending.forced(operator::Force::Char));
                        return Vec::new();
                    }
                    if key == Key::Char('V') {
                        self.pending = Pending::Operator(pending.forced(operator::Force::Line));
                        return Vec::new();
                    }
                }
                // Same cancellation as a held modifier after a bare `g`/`z`
                // prefix above: an operator's motion grammar has no other
                // `Ctrl`/`Alt`/`Cmd` chords of its own, so one held here
                // must cancel the operator rather than reach
                // `handle_operator_motion`'s match on the chord's bare
                // letter (`d<C-w>` must not run as `dw`).
                if is_unbound_chord(&key, mods) {
                    self.pending_count = None;
                    self.mark_unhandled();
                    return Vec::new();
                }
                return operator::handle_operator_motion(self, buf, ctx, reg, pending, key);
            }
            Pending::Replace(count) => {
                // `r<C-c>`/`r<C-[>` must leave the character under the
                // cursor alone, not replace it with the chord's own
                // letter — same cancellation as every other pending here.
                if is_unbound_chord(&key, mods) {
                    self.mark_unhandled();
                    return Vec::new();
                }
                return operator_change::replace_chars(self, buf, ctx, count, key);
            }
            Pending::Mark => {
                if is_unbound_chord(&key, mods) {
                    self.mark_unhandled();
                    return Vec::new();
                }
                if let Key::Char(name) = key {
                    self.marks
                        .set(name, self.primary_pos(), self.document_id.clone());
                }
                return Vec::new();
            }
            Pending::JumpMark(exact) => {
                if is_unbound_chord(&key, mods) {
                    self.mark_unhandled();
                    return Vec::new();
                }
                if let Key::Char(name) = key {
                    return self.jump_to_mark(buf, name, exact);
                }
                return Vec::new();
            }
            Pending::MacroRecord => {
                if is_unbound_chord(&key, mods) {
                    self.mark_unhandled();
                    return Vec::new();
                }
                if let Key::Char(name) = key {
                    macros::start_recording(self, name);
                }
                return Vec::new();
            }
            // Never actually reached: `Self::handle_key_mod_with_registers`
            // consumes `Pending::MacroPlay` itself, ahead of
            // `marks::TrackedBuffer`'s wrapping, before this function is
            // ever called with it still pending — see that function's own
            // doc comment for why. Kept only so this match stays
            // exhaustive over every `Pending` variant.
            Pending::MacroPlay(_) => return Vec::new(),
        }

        if let Key::Char(c) = key {
            if c.is_ascii_digit() && (c != '0' || self.pending_count.is_some()) {
                let digit = (c as u8 - b'0') as usize;
                let count = self
                    .pending_count
                    .unwrap_or(0)
                    .saturating_mul(10)
                    .saturating_add(digit);
                self.pending_count = Some(count);
                return Vec::new();
            }
        }
        // `"x` names a register for whichever command follows — it must
        // not consume a count typed before it (`3"ap` pastes 3 times from
        // register `a`), so this is handled before `pending_count` is
        // taken below.
        if key == Key::Char('"') {
            self.pending = Pending::Register;
            return Vec::new();
        }
        let explicit_count = self.pending_count.take();
        let count = explicit_count.unwrap_or(1);
        let named_register = self.pending_register.take();
        let pos = self.primary_pos();
        // `Ctrl-A`/`Ctrl-X`: checked ahead of the plain-key match below so
        // the held `Ctrl` doesn't fall through to `a`'s/`x`'s own
        // unmodified bindings (`a` enters Insert after the cursor, `x`
        // deletes forward). Windows AltGr reaches here as `Ctrl`+`Alt`
        // together (`is_composed_text`'s own doc) — skipped so its
        // composed character (an umlaut, `{`, `@`, …) falls through to the
        // plain-key match below as typed text instead of being swallowed
        // as an unbound chord.
        if mods.ctrl && !is_composed_text(&key, mods) {
            match key {
                Key::Char('a') => {
                    return addsub::increment_number_at_cursor(self, buf, ctx, count_as_i64(count));
                }
                Key::Char('x') => {
                    return addsub::increment_number_at_cursor(
                        self,
                        buf,
                        ctx,
                        -count_as_i64(count),
                    );
                }
                Key::Char('o') => return self.jump_list_navigate(buf, count, false),
                Key::Char('i') => return self.jump_list_navigate(buf, count, true),
                Key::Char('r') => {
                    // `Self::undo_cursor_stack`'s own doc comment: undoes
                    // `u`/`U`'s own cursor landing, one popped
                    // `redo_cursor_stack` entry per step redone.
                    let mut current = self.primary_pos();
                    let mut target = None;
                    for _ in 0..count.max(1) {
                        let Some(before) = self.redo_cursor_stack.pop() else {
                            break;
                        };
                        self.undo_cursor_stack.push(current);
                        current = before;
                        target = Some(before);
                    }
                    if let Some(pos) = target.or_else(|| self.marks.get('[')) {
                        self.set_primary_cursor(pos);
                    }
                    return vec![Effect::Redo { count }];
                }
                Key::Char('d') => {
                    self.ctrl_d_u(buf, ctx, explicit_count, true);
                    return Vec::new();
                }
                Key::Char('u') => {
                    self.ctrl_d_u(buf, ctx, explicit_count, false);
                    return Vec::new();
                }
                Key::Char('f') => {
                    self.ctrl_f(buf, ctx, count);
                    return Vec::new();
                }
                Key::Char('b') => {
                    self.ctrl_b(buf, ctx, count);
                    return Vec::new();
                }
                Key::Char('e') => {
                    self.ctrl_e_y(buf, ctx, count, true);
                    return Vec::new();
                }
                Key::Char('y') => {
                    self.ctrl_e_y(buf, ctx, count, false);
                    return Vec::new();
                }
                // `Ctrl-W{cmd}`: window commands (split, close, move
                // focus, …) are a host's own job — this crate has no
                // concept of more than one window.
                Key::Char('w') => {
                    self.pending = Pending::CtrlW;
                    return Vec::new();
                }
                Key::Char('v') => return crate::visual::enter(self, buf, VisualKind::Block),
                // No binding for this `Ctrl-{char}` — swallowed here so it
                // never reaches the plain-key grammar below as its own
                // unmodified letter: `Ctrl-S` must not fall through to `s`'s
                // substitute-char binding, nor `Ctrl-C`/`Ctrl-[` to `c`'s
                // change-operator or a bare `[`. Reported `Unhandled`, not a
                // silent no-op: this is exactly the chord a host maps
                // through its own leader/Lua bindings.
                Key::Char(_) => {
                    self.mark_unhandled();
                    return Vec::new();
                }
                // A `Ctrl` + named key (`Ctrl-Left`, `Ctrl-Home`, …) has no
                // binding of its own here — left to fall through to its
                // bare/unmodified binding below (Vim's own `Ctrl-Home`/
                // `Ctrl-End`/`Ctrl-Left`/`Ctrl-Right` bindings aren't this
                // crate's motions to reimplement) rather than swallowed.
                _ => {}
            }
        }
        // `Alt`/`Cmd` have no Normal-mode bindings of their own — held
        // alongside any key, they must not fall through to that key's
        // unmodified binding either. macOS Option can still compose a
        // printable character this way (`is_composed_text`'s own doc) —
        // skipped so it falls through to the plain-key match below as
        // typed text instead. Reported `Unhandled`, not a silent no-op, for
        // the same leader/Lua-mapping reason as the `Ctrl` chord above.
        if (mods.alt || mods.cmd) && !is_composed_text(&key, mods) {
            self.mark_unhandled();
            return Vec::new();
        }
        match key {
            Key::Char('h') => self.move_to(motion::left(buf, ctx, pos, count, "h")),
            Key::Named(NamedKey::Backspace) => {
                self.move_to(motion::left(buf, ctx, pos, count, "b"))
            }
            Key::Named(NamedKey::Left) => self.move_to(motion::left(buf, ctx, pos, count, "<")),
            Key::Char('l') => self.move_to(motion::right(buf, ctx, pos, count, "l")),
            Key::Char(' ') => self.move_to(motion::right(buf, ctx, pos, count, "s")),
            Key::Named(NamedKey::Right) => self.move_to(motion::right(buf, ctx, pos, count, ">")),
            Key::Char('j') | Key::Named(NamedKey::Down) => self.move_v(buf, ctx, count, true),
            Key::Char('k') | Key::Named(NamedKey::Up) => self.move_v(buf, ctx, count, false),
            // `<PageDown>`/`<PageUp>`: real Vim's own aliases for
            // `Ctrl-F`/`Ctrl-B`, unlike the `Ctrl` chords above not gated
            // on any modifier.
            Key::Named(NamedKey::PageDown) => {
                self.ctrl_f(buf, ctx, count);
                return Vec::new();
            }
            Key::Named(NamedKey::PageUp) => {
                self.ctrl_b(buf, ctx, count);
                return Vec::new();
            }
            Key::Char(c @ ('w' | 'W')) => {
                let to = motion::word_forward(buf, ctx, pos, count, c == 'W');
                self.move_to_or_fail(pos, to);
            }
            Key::Char(c @ ('b' | 'B')) => {
                let to = motion::word_backward(buf, ctx, pos, count, c == 'B');
                self.move_to_or_fail(pos, to);
            }
            Key::Char(c @ ('e' | 'E')) => {
                let to = motion::word_end(buf, ctx, pos, count, c == 'E');
                self.move_to_or_fail(pos, to);
            }
            Key::Char('0') | Key::Named(NamedKey::Home) => self.move_to(Pos::new(pos.line, 0)),
            Key::Char('^') => self.move_to(motion::first_non_blank(buf, pos.line)),
            Key::Char('$') | Key::Named(NamedKey::End) => match motion::line_end(buf, pos, count) {
                Some(to) => {
                    self.set_primary_cursor(to);
                    self.curswant = Some(motion::CURSWANT_EOL);
                }
                // Vim's own bell-on-failure, read back by
                // `crate::macros::play` to abort a macro right here.
                None => self.command_failed = true,
            },
            Key::Char('|') => {
                self.set_primary_cursor(motion::column(buf, ctx, pos, count));
                self.curswant = Some(count - 1);
            }
            Key::Char(c @ ('f' | 'F' | 't' | 'T')) => {
                if let Some(kind) = motion::FindKind::from_key(c) {
                    self.pending = Pending::Find(kind, count);
                }
            }
            Key::Char(c @ (';' | ',')) => {
                if let Some((kind, target)) = self.last_find {
                    let kind = if c == ',' { kind.reversed() } else { kind };
                    match motion::find_char(buf, pos, kind, target, count, true) {
                        Some(to) => self.move_to(to),
                        None => self.command_failed = true,
                    }
                }
            }
            Key::Char('%') => {
                let to = match explicit_count {
                    Some(n) => {
                        let want = self.curswant(buf, ctx);
                        motion::percent_line(buf, ctx, n, want)
                    }
                    None => motion::match_pair(buf, pos),
                };
                match to {
                    Some(to) => {
                        self.record_jump(pos, to.line);
                        if explicit_count.is_some() {
                            let want = self.curswant(buf, ctx);
                            self.line_jump_to(buf, ctx, to, want);
                        } else {
                            self.move_to(to);
                        }
                    }
                    // Vim's own bell-on-failure, read back by
                    // `crate::macros::play` to abort a macro right here.
                    None => self.command_failed = true,
                }
            }
            Key::Char(c @ ('(' | ')')) => match motion::sentence(buf, pos, count, c == ')') {
                Some(to) => {
                    self.record_jump(pos, to.line);
                    self.move_to(to);
                }
                None => self.command_failed = true,
            },
            Key::Char(c @ ('{' | '}')) => match motion::paragraph(buf, pos, count, c == '}') {
                Some(to) => {
                    self.record_jump(pos, to.line);
                    self.move_to(crate::operator::clamp_cursor_col(buf, to));
                }
                None => self.command_failed = true,
            },
            Key::Char('G') => {
                let want = self.curswant(buf, ctx);
                let to = motion::goto_line(buf, ctx, explicit_count, true, want);
                self.record_jump(pos, to.line);
                self.line_jump_to(buf, ctx, to, want);
            }
            Key::Char('g') => self.pending = Pending::G(explicit_count, named_register),
            Key::Char('z') => self.pending = Pending::Z(explicit_count),
            Key::Char('H') => self.motion_h(buf, ctx, count),
            Key::Char('M') => self.motion_m(buf, ctx),
            Key::Char('L') => self.motion_l(buf, ctx, count),
            Key::Char('u') => {
                // The cursor lands back where it was *before* the change
                // being undone (`:h undo-redo`) —
                // `Self::undo_cursor_stack`'s own doc comment. `count`
                // undoes that many steps in one go, so only the oldest
                // step's pre-change position in this batch is the one
                // that ends up landing; each one popped is pushed onto
                // `Self::redo_cursor_stack` so `Ctrl-R` can return here.
                //
                // Only once the stack is empty does `u` fall back to this
                // crate's own `` `[ `` mark, clamped by the host's generic
                // `Effect::Undo` handling. A step the host commits without
                // this engine opening it has an entry only when the host
                // reports it through `Self::note_host_undo_step` (an ex
                // command line); otherwise (`=`, a host edit) a `u` on it
                // pops the entry of the change before it.
                // A `u` inside a replay first undoes the replay's own
                // changes so far, which the host commits as their own step
                // right before it undoes (`Self::replay_undo`).
                let mut current = self.primary_pos();
                let mut target = None;
                let mut steps = count.max(1);
                if let Some(r) = self.replay_undo.as_mut() {
                    if let (Some(start), true) = (r.start, r.changed) {
                        *r = ReplayUndo::default();
                        self.redo_cursor_stack.push(current);
                        current = start;
                        target = Some(start);
                        steps -= 1;
                    }
                }
                for _ in 0..steps {
                    let Some(before) = self.undo_cursor_stack.pop() else {
                        break;
                    };
                    self.redo_cursor_stack.push(current);
                    current = before;
                    target = Some(before);
                }
                if let Some(pos) = target.or_else(|| self.marks.get('[')) {
                    self.set_primary_cursor(pos);
                }
                return vec![Effect::Undo { count }];
            }
            // Vim ignores a count on `U` (`:h U`); it always toggles the
            // one tracked line between its two states.
            Key::Char('U') => return self.undo_line(buf),
            Key::Char('m') => self.pending = Pending::Mark,
            Key::Char('`') => self.pending = Pending::JumpMark(true),
            Key::Char('\'') => self.pending = Pending::JumpMark(false),
            Key::Char('q') => {
                if self.recording.is_some() {
                    macros::stop_recording(self, reg);
                } else {
                    self.pending = Pending::MacroRecord;
                }
            }
            Key::Char('@') => self.pending = Pending::MacroPlay(count),
            Key::Char(c @ ('/' | '?')) => {
                self.pending_search = Some(crate::search::PendingSearch::new(c == '/', count));
            }
            Key::Char(c @ ('n' | 'N')) => {
                let forward = (c == 'n') == self.last_search_forward;
                return crate::search::step(self, buf, ctx, forward, count);
            }
            Key::Char(c @ ('*' | '#')) => {
                return crate::search::search_word_under_cursor(
                    self,
                    buf,
                    ctx,
                    c == '*',
                    true,
                    count,
                )
            }
            Key::Char('_') => self.move_to_line_start(buf, pos, count - 1, true),
            Key::Char('+') | Key::Named(NamedKey::Enter) => {
                self.move_to_line_start(buf, pos, count, true)
            }
            Key::Char('-') => self.move_to_line_start(buf, pos, count, false),
            Key::Char('d') => {
                self.pending = Pending::Operator(operator::Pending {
                    op: operator::Op::Delete,
                    count: explicit_count,
                    register: named_register,
                    force: None,
                });
            }
            Key::Char('y') => {
                self.pending = Pending::Operator(operator::Pending {
                    op: operator::Op::Yank,
                    count: explicit_count,
                    register: named_register,
                    force: None,
                });
            }
            Key::Char('c') => {
                self.pending = Pending::Operator(operator::Pending {
                    op: operator::Op::Change,
                    count: explicit_count,
                    register: named_register,
                    force: None,
                });
            }
            Key::Char('<') => {
                self.pending = Pending::Operator(operator::Pending {
                    op: operator::Op::ShiftLeft,
                    count: explicit_count,
                    register: named_register,
                    force: None,
                });
            }
            Key::Char('>') => {
                self.pending = Pending::Operator(operator::Pending {
                    op: operator::Op::ShiftRight,
                    count: explicit_count,
                    register: named_register,
                    force: None,
                });
            }
            Key::Char('=') => {
                self.pending = Pending::Operator(operator::Pending {
                    op: operator::Op::HostIndent,
                    count: explicit_count,
                    register: named_register,
                    force: None,
                });
            }
            Key::Char('r') => self.pending = Pending::Replace(count),
            Key::Char(':') => self.pending_command_line = Some(String::new()),
            // `&` (`:h &`): Vim's synonym for a bare `:s` — the last
            // substitution again on the current line (or `[count]` lines),
            // without its flags. The host's ex layer runs it.
            Key::Char('&') => {
                let line = match explicit_count {
                    Some(n) if n > 1 => format!(".,.+{}s", n - 1),
                    _ => "s".to_string(),
                };
                return self.submit_command_line(&line);
            }
            Key::Char('C') => {
                return operator_change::change_to_eol(self, buf, ctx, reg, count, named_register)
            }
            Key::Char('s') => {
                return operator_change::substitute_char(self, buf, ctx, reg, count, named_register)
            }
            Key::Char('S') => {
                return operator_change::change_lines(self, buf, ctx, reg, count, named_register)
            }
            Key::Char('~') => return operator_case::toggle_case_at_cursor(self, buf, count),
            Key::Char('J') => return operator_shift_join::join_lines(self, buf, ctx, count),
            // `<Del>`: Vim's own alias for `x` (`:h i_<Del>` covers Insert
            // mode; Normal mode's own binding is undocumented but real, and
            // matches `x` exactly, including its count/register).
            Key::Char('x') | Key::Named(NamedKey::Delete) => {
                return operator::delete_char_forward(self, buf, reg, count, named_register)
            }
            Key::Char('X') => {
                return operator::delete_char_backward(self, buf, reg, count, named_register)
            }
            Key::Char('D') => {
                return operator::delete_to_eol(self, buf, reg, count, named_register)
            }
            Key::Char('Y') => {
                return operator::yank_current_lines(self, buf, reg, count, named_register)
            }
            Key::Char('p') => {
                return operator::put(
                    self,
                    buf,
                    reg,
                    count,
                    named_register,
                    operator::PutSide::After,
                    false,
                )
            }
            Key::Char('P') => {
                return operator::put(
                    self,
                    buf,
                    reg,
                    count,
                    named_register,
                    operator::PutSide::Before,
                    false,
                )
            }
            Key::Char('i') => {
                return insert::enter_insert(self, buf, ctx, insert::EntryKind::I, count)
            }
            Key::Char('I') => {
                return insert::enter_insert(self, buf, ctx, insert::EntryKind::UpperI, count)
            }
            Key::Char('a') => {
                return insert::enter_insert(self, buf, ctx, insert::EntryKind::A, count)
            }
            Key::Char('A') => {
                return insert::enter_insert(self, buf, ctx, insert::EntryKind::UpperA, count)
            }
            Key::Char('o') => {
                return insert::enter_insert(self, buf, ctx, insert::EntryKind::O, count)
            }
            Key::Char('O') => {
                return insert::enter_insert(self, buf, ctx, insert::EntryKind::UpperO, count)
            }
            Key::Char('R') => return insert::enter_replace(self, buf, ctx, count),
            Key::Char('v') => return crate::visual::enter(self, buf, VisualKind::Char),
            Key::Char('V') => return crate::visual::enter(self, buf, VisualKind::Line),
            // `Z`: every real-Vim `ZZ`/`ZQ` binding needs one more key
            // (`is_argument_shaped_key`'s own rationale, generalised to a
            // key this crate's grammar never treats as a complete command
            // on its own) — wait for it so the whole chord is reported
            // unhandled together.
            Key::Char(c @ 'Z') => self.pending = Pending::BarePrefix(c),
            // `[`/`]`: waits for the key completing a section,
            // unmatched-bracket, method-start or indent-adjusted-put
            // motion, with the count and register typed before the prefix
            // (`handle_bracket_key`).
            Key::Char(c @ ('[' | ']')) => self.pending = Pending::Bracket(c, count, named_register),
            _ => self.mark_unhandled(),
        }
        Vec::new()
    }

    /// The key after a `g` prefix in Normal mode; `count` is the count typed
    /// before the `g`, `register` whichever register was named before that.
    fn handle_g_key<B: TextBuffer, R: RegisterStore>(
        &mut self,
        buf: &mut B,
        ctx: &HostContext,
        reg: &mut R,
        key: Key,
        count: Option<usize>,
        register: Option<char>,
    ) -> Vec<Effect> {
        let pos = self.primary_pos();
        let n = count.unwrap_or(1);
        match key {
            Key::Char('g') => {
                let want = self.curswant(buf, ctx);
                let to = motion::goto_line(buf, ctx, count, false, want);
                self.record_jump(pos, to.line);
                self.line_jump_to(buf, ctx, to, want);
            }
            Key::Char(c @ ('e' | 'E')) => {
                let to = motion::word_end_backward(buf, ctx, pos, n, c == 'E');
                self.move_to_or_fail(pos, to);
            }
            Key::Char('_') => match motion::last_non_blank(buf, pos, n) {
                Some(to) => self.move_to(to),
                // Vim's own bell-on-failure, read back by
                // `crate::macros::play` to abort a macro right here.
                None => self.command_failed = true,
            },
            Key::Char('i') => {
                let target = self.last_insert_left_pos.unwrap_or(pos);
                return insert::enter_insert_at(self, buf, ctx, target, n);
            }
            Key::Char('I') => {
                return insert::enter_insert_at(self, buf, ctx, Pos::new(pos.line, 0), n);
            }
            Key::Char('R') => return insert::enter_virtual_replace(self, buf, ctx, n),
            Key::Char('p') => {
                return operator::put(self, buf, reg, n, register, operator::PutSide::After, true)
            }
            Key::Char('P') => {
                return operator::put(self, buf, reg, n, register, operator::PutSide::Before, true)
            }
            Key::Char('~') => {
                self.pending = Pending::Operator(operator::Pending {
                    op: operator::Op::CaseToggle,
                    count,
                    register,
                    force: None,
                });
            }
            Key::Char('u') => {
                self.pending = Pending::Operator(operator::Pending {
                    op: operator::Op::CaseLower,
                    count,
                    register,
                    force: None,
                });
            }
            Key::Char('U') => {
                self.pending = Pending::Operator(operator::Pending {
                    op: operator::Op::CaseUpper,
                    count,
                    register,
                    force: None,
                });
            }
            Key::Char('?') => {
                self.pending = Pending::Operator(operator::Pending {
                    op: operator::Op::Rot13,
                    count,
                    register,
                    force: None,
                });
            }
            Key::Char('J') => return operator_shift_join::join_lines_no_space(self, buf, n),
            Key::Char(';') => self.change_list_navigate(buf, n, false),
            Key::Char(',') => self.change_list_navigate(buf, n, true),
            Key::Char(c @ ('*' | '#')) => {
                return crate::search::search_word_under_cursor(self, buf, ctx, c == '*', false, n)
            }
            // `gn`/`gN` (`:h gn`): selects the next/previous search match
            // as a Visual selection, the same direction rule as `n`/`N`.
            Key::Char(c @ ('n' | 'N')) => {
                let forward = (c == 'n') == self.last_search_forward;
                return crate::search::gn_select(self, buf, ctx, forward, n);
            }
            // `g&` (`:h g&`): Vim's synonym for `:%s//~/&` — the last
            // substitution's replacement and flags over every line, with
            // the last search pattern. The host's ex layer runs it.
            Key::Char('&') => return self.submit_command_line("%s//~/&"),
            // `gd`/`gr`: host-owned (an LSP go-to-definition/references),
            // same as `=`'s `Effect::HostCommand` for reindenting — this
            // crate has no symbol table of its own to resolve either one.
            Key::Char('d') => {
                return vec![Effect::host_command(
                    CommandId::GO_TO_DEFINITION,
                    Vec::new(),
                )]
            }
            Key::Char('r') => {
                return vec![Effect::host_command(
                    CommandId::GO_TO_REFERENCES,
                    Vec::new(),
                )]
            }
            // `g@{motion}`: calls a host-supplied `'operatorfunc'` over a
            // motion's range — a different range-builder from this
            // crate's own operator-pending grammar (`crate::operator`),
            // and the function itself is always host-defined, so the
            // host is the only side that can interpret the motion key
            // after it anyway.
            Key::Char('@') => self.pending = Pending::OperatorFunc,
            Key::Char('v') => return crate::visual::reselect(self, buf),
            // `gq`/`gw`: the `'textwidth'` reflow operator
            // (`crate::operator_format`), taking any motion or text object.
            Key::Char(c @ ('q' | 'w')) => {
                self.pending = Pending::Operator(operator::Pending {
                    op: operator::Op::Format {
                        keep_cursor: c == 'w',
                    },
                    count,
                    register,
                    force: None,
                });
            }
            // An unrecognised mark/register-name continuation (`` g` ``,
            // `g'`, `g"`, `gm`) swallows its own name argument rather than
            // letting it start a fresh, unrelated command — see
            // [`is_mark_or_register_shaped`]. Anything else unrecognised
            // (`gf`, `gt`, `gx`, …) is a complete two-key chord this crate
            // doesn't implement, reported [`KeyOutcome::Unhandled`]
            // straight away.
            // Screen-line motions (`:h gj`, `:h g0`): each works on the
            // wrap segment the cursor sits in ([`motion::screen_segments`]),
            // which is the whole line when `'wrap'` is off.
            Key::Char('j' | 'k') | Key::Named(NamedKey::Down | NamedKey::Up) => {
                let down = matches!(key, Key::Char('j') | Key::Named(NamedKey::Down));
                let want = self.curswant(buf, ctx);
                match motion::screen_vertical(buf, ctx, pos, want, n, down) {
                    Some((to, want)) => {
                        self.set_primary_cursor(to);
                        self.curswant = Some(want);
                    }
                    None => self.command_failed = true,
                }
            }
            Key::Char('0') | Key::Named(NamedKey::Home) => {
                self.move_to(motion::screen_line_start(buf, ctx, pos));
            }
            Key::Char('^') => self.move_to(motion::screen_line_first_non_blank(buf, ctx, pos)),
            Key::Char('$') | Key::Named(NamedKey::End) => {
                match motion::screen_line_end(buf, ctx, pos, n) {
                    Some(to) => self.move_to(to),
                    None => self.command_failed = true,
                }
            }
            Key::Char('m') => self.move_to(motion::screen_line_middle(buf, ctx, pos)),
            Key::Char('M') => {
                let percent = count.unwrap_or(50);
                self.move_to(motion::line_text_percent(buf, ctx, pos, percent));
            }
            Key::Char('o') => {
                let to = motion::byte_offset(buf, n);
                self.record_jump(pos, to.line);
                self.move_to(to);
            }
            Key::Char(c) if is_mark_or_register_shaped(c) => self.pending = Pending::Swallow,
            _ => self.mark_unhandled(),
        }
        Vec::new()
    }

    /// The key after a `z` prefix in Normal mode: `t`/`z`/`b` scroll the
    /// window so the cursor's line sits at the top/center/bottom without
    /// moving the cursor; `<CR>`/`.`/`-` do the same and then also move it
    /// to the line's first non-blank. `h`/`l`/`H`/`L`/`s`/`e` scroll
    /// horizontally instead (`count` applies only to `h`/`l`; `H`/`L`
    /// always step half a screen width, same as real Vim), and are a no-op
    /// when `ctx.wrap` is set, matching real Vim's "only works when 'wrap'
    /// is off" (`:h zh`). `a`/`A`/`c`/`C`/`o`/`O`/`v`/`R`/`M`/`f{motion}`/
    /// `F`/`d`/`D`/`E`/`j`/`k` are the fold commands
    /// ([`Self::fold_toggle`]/[`Self::fold_open`]/[`Self::fold_close`]/
    /// [`Self::fold_reveal`]/[`Self::fold_delete`]'s own docs). Any other
    /// key is reported unhandled.
    fn handle_z_key<B: TextBuffer>(
        &mut self,
        buf: &mut B,
        ctx: &HostContext,
        key: Key,
        z_count: Option<usize>,
    ) -> Vec<Effect> {
        let count = z_count.unwrap_or(1);
        match key {
            Key::Char('t') => self.scroll_cursor_to(buf, ctx, ZLanding::Top, false),
            Key::Char('z') => self.scroll_cursor_to(buf, ctx, ZLanding::Center, false),
            Key::Char('b') => self.scroll_cursor_to(buf, ctx, ZLanding::Bottom, false),
            Key::Named(NamedKey::Enter) => self.scroll_cursor_to(buf, ctx, ZLanding::Top, true),
            Key::Char('.') => self.scroll_cursor_to(buf, ctx, ZLanding::Center, true),
            Key::Char('-') => self.scroll_cursor_to(buf, ctx, ZLanding::Bottom, true),
            // `zh`/`zl`/`zH`/`zL`/`zs`/`ze` only work when `'wrap'` is off
            // (`:h zh`); with `'wrap'` on, a wrapped line has no horizontal
            // viewport to scroll, so real Vim leaves the cursor and
            // `w_leftcol` untouched.
            Key::Char('h') if !ctx.wrap => self.scroll_h_by(buf, ctx, count, false),
            Key::Char('l') if !ctx.wrap => self.scroll_h_by(buf, ctx, count, true),
            Key::Char('H') if !ctx.wrap => self.scroll_h_half_screen(buf, ctx, false),
            Key::Char('L') if !ctx.wrap => self.scroll_h_half_screen(buf, ctx, true),
            Key::Char('s') if !ctx.wrap => {
                let display_col = motion::display_col(buf, ctx, self.primary_pos());
                self.scroll_left = scroll::scroll_cursor_left_edge(display_col);
            }
            Key::Char('e') if !ctx.wrap => {
                let display_col = motion::display_col(buf, ctx, self.primary_pos());
                self.scroll_left = scroll::scroll_cursor_right_edge(ctx, display_col);
            }
            Key::Char('h' | 'l' | 'H' | 'L' | 's' | 'e') => {}
            // `zf{motion}`/`zf{text-object}`: fold-create operator, parsed
            // through the same motion/text-object grammar `d`/`y`/`c` use
            // (`operator::Op::Fold`), so `zfapdd` doesn't leave `ap` to
            // run as an unrelated fresh command. The count typed before
            // `z` (`2zfj`) is this operator's own count, multiplying with
            // the motion's own the same way `handle_operator_motion`'s
            // `Counts { op, motion }` does for every other operator.
            Key::Char('f') => {
                self.pending = Pending::Operator(operator::Pending {
                    op: operator::Op::Fold,
                    count: z_count,
                    register: None,
                    force: None,
                });
            }
            // `zF`: folds `count` lines (default 1, a no-op — there's
            // nothing to hide) from the cursor, with no motion to wait
            // for (`:h zF`).
            Key::Char('F') => return self.fold_create_count(buf, count),
            Key::Char('a') => return self.fold_toggle(buf, ctx, false),
            Key::Char('A') => return self.fold_toggle(buf, ctx, true),
            Key::Char('o') => return self.fold_open(ctx, false),
            Key::Char('O') => return self.fold_open(ctx, true),
            Key::Char('c') | Key::Char('C') => return self.fold_close(buf, ctx),
            Key::Char('v') => return self.fold_reveal(ctx),
            Key::Char('R') => return vec![Effect::Fold(FoldAction::OpenAll)],
            Key::Char('M') => return vec![Effect::Fold(FoldAction::CloseAll)],
            Key::Char('E') => return vec![Effect::Fold(FoldAction::DeleteAll)],
            Key::Char('d') => return self.fold_delete(ctx, false),
            Key::Char('D') => return self.fold_delete(ctx, true),
            // `zj`/`zk`: move to the start of the next / end of the
            // previous defined fold (`:h zj`'s own asymmetry with `zk` —
            // the *end*, not the start). Vim's own bell-on-failure, read
            // back by a macro replay to abort, when there's no further
            // fold to jump to.
            Key::Char('j') => match ctx.resolve_fold_next_start(self.primary_pos().line) {
                Some(line) => self.move_to(Pos::new(line, 0)),
                None => self.command_failed = true,
            },
            Key::Char('k') => match ctx.resolve_fold_prev_end(self.primary_pos().line) {
                Some(line) => self.move_to(Pos::new(line, 0)),
                None => self.command_failed = true,
            },
            // See `handle_g_key`'s own matching arm: a mark/register-name
            // continuation swallows its argument, anything else
            // unrecognised (`zm`, …) is a complete two-key chord reported
            // unhandled straight away.
            Key::Char(c) if is_mark_or_register_shaped(c) => self.pending = Pending::Swallow,
            _ => self.mark_unhandled(),
        }
        Vec::new()
    }

    /// `zF`: folds `count` lines total from the cursor (default 1, a
    /// no-op) — [`Self::handle_z_key`]'s own count-only fold command.
    fn fold_create_count<B: TextBuffer>(&mut self, buf: &B, count: usize) -> Vec<Effect> {
        let pos = self.primary_pos();
        let max_line = buf.line_count().saturating_sub(1);
        let end = (pos.line + count.saturating_sub(1)).min(max_line);
        if end <= pos.line {
            self.command_failed = true;
            return Vec::new();
        }
        vec![Effect::Fold(FoldAction::Close {
            range: Range::new(Pos::new(pos.line, 0), Pos::new(end, 0)),
        })]
    }

    /// `za`/`zA`: toggles the fold at the cursor — opens it
    /// (`recursive` selects `zA`'s own recursive-open) if it's closed,
    /// otherwise closes it the same way [`Self::fold_close`] does (`zC`'s
    /// own doc explains why a recursive close isn't distinguishable from
    /// a plain one in this crate's fold model, so `zA`'s close branch
    /// reuses it unchanged).
    fn fold_toggle<B: TextBuffer>(
        &mut self,
        buf: &mut B,
        ctx: &HostContext,
        recursive: bool,
    ) -> Vec<Effect> {
        let pos = self.primary_pos();
        if let Some(range) = ctx.resolve_fold_query(pos) {
            return vec![Effect::Fold(FoldAction::Open { range, recursive })];
        }
        self.fold_close(buf, ctx)
    }

    /// `zo`/`zO`: opens the closed fold at the cursor, recursively for
    /// `zO`. A no-op, not a failure, when nothing there is closed —
    /// matching real Vim's own leniency for a target that's already open.
    fn fold_open(&mut self, ctx: &HostContext, recursive: bool) -> Vec<Effect> {
        let pos = self.primary_pos();
        match ctx.resolve_fold_query(pos) {
            Some(range) => vec![Effect::Fold(FoldAction::Open { range, recursive })],
            None => Vec::new(),
        }
    }

    /// `zc`/`zC`/`za`/`zA`'s close branch: closes the fold *defined* at
    /// the cursor, open or already closed (closing an already-closed one
    /// is a harmless no-op — `View::close_fold`'s own idempotence).
    /// Lifts the cursor to the fold's header when closing it would
    /// otherwise hide the line the cursor is on. Vim's own bell-on-
    /// failure when nothing is defined there at all.
    fn fold_close<B: TextBuffer>(&mut self, buf: &B, ctx: &HostContext) -> Vec<Effect> {
        let pos = self.primary_pos();
        let Some(range) = ctx.resolve_fold_def_query(pos) else {
            self.command_failed = true;
            return Vec::new();
        };
        if pos.line > range.start.line && pos.line <= range.end.line {
            self.move_to(motion::first_non_blank(buf, range.start.line));
        }
        vec![Effect::Fold(FoldAction::Close { range })]
    }

    /// `zv`: opens every closed fold hiding the cursor, at every nesting
    /// level — real Vim's "View cursor line" (`:h zv`).
    fn fold_reveal(&mut self, ctx: &HostContext) -> Vec<Effect> {
        let pos = self.primary_pos();
        ctx.resolve_fold_chain_at(pos)
            .into_iter()
            .map(|range| {
                Effect::Fold(FoldAction::Open {
                    range,
                    recursive: false,
                })
            })
            .collect()
    }

    /// `zd`/`zD`: deletes the fold at the cursor, recursively (every fold
    /// nested inside it too) for `zD` — the closed fold the cursor's line
    /// is in when there is one, otherwise the innermost defined fold
    /// containing it (`:h zd`). Vim's own bell-on-failure when there's no
    /// fold there at all.
    fn fold_delete(&mut self, ctx: &HostContext, recursive: bool) -> Vec<Effect> {
        let pos = self.primary_pos();
        match ctx
            .resolve_fold_query(pos)
            .or_else(|| ctx.resolve_fold_def_query(pos))
        {
            Some(range) => vec![Effect::Fold(FoldAction::Delete { range, recursive })],
            None => {
                self.command_failed = true;
                Vec::new()
            }
        }
    }

    /// The key after a `[`/`]` prefix (`first`) in Normal mode, with the
    /// count typed before it: `[[`/`]]` (section), `[(`/`])`/`[{`/`]}`
    /// (unmatched bracket), `[m`/`]m` (method start) and `[z`/`]z` (start/
    /// end of the fold defined at the cursor). Every other continuation
    /// (`[c`/`]c`, `[p`/`]p`, `[%`/`]%`, …) isn't implemented, reported
    /// unhandled the same way [`Self::handle_z_key`]'s own unrecognised
    /// continuations are.
    fn handle_bracket_key<B: TextBuffer + ?Sized>(
        &mut self,
        buf: &B,
        ctx: &HostContext,
        first: char,
        second: char,
        count: usize,
    ) -> Vec<Effect> {
        let forward = first == ']';
        let pos = self.primary_pos();
        if second == 'z' {
            // `[z`/`]z`: start/end of the fold *defined* at the cursor
            // (open or closed) — `:h [z`.
            let to =
                ctx.resolve_fold_def_query(pos)
                    .map(|range| if forward { range.end } else { range.start });
            match to {
                Some(to) => self.move_to(crate::operator::clamp_cursor_col(buf, to)),
                None => self.command_failed = true,
            }
            return Vec::new();
        }
        let to = match second {
            _ if second == first => {
                let to = motion::section(buf, pos, count, forward);
                if let Some(to) = to {
                    // `[[`/`]]` are jump motions (`:h jump-motions`), same
                    // as `%`/`(`/`)`/`{`/`}` above.
                    self.record_jump(pos, to.line);
                }
                to
            }
            '(' if first == '[' => motion::unmatched_bracket(buf, pos, '(', ')', count, true),
            ')' if first == ']' => motion::unmatched_bracket(buf, pos, '(', ')', count, false),
            '{' if first == '[' => motion::unmatched_bracket(buf, pos, '{', '}', count, true),
            '}' if first == ']' => motion::unmatched_bracket(buf, pos, '{', '}', count, false),
            'm' => motion::method_start(buf, pos, count, forward),
            _ => {
                self.mark_unhandled();
                return Vec::new();
            }
        };
        match to {
            Some(to) => self.move_to(crate::operator::clamp_cursor_col(buf, to)),
            // Vim's own bell-on-failure, read back by
            // `crate::macros::play` to abort a macro right here.
            None => self.command_failed = true,
        }
        Vec::new()
    }

    /// The remembered display column `j`/`k` aim for: the one a vertical
    /// motion left behind, otherwise the cursor's own.
    pub(crate) fn curswant<B: TextBuffer>(&self, buf: &B, ctx: &HostContext) -> usize {
        self.curswant
            .unwrap_or_else(|| motion::display_col(buf, ctx, self.primary_pos()))
    }

    /// Moves the cursor for a motion that resets `curswant` to wherever it
    /// lands (every motion but `j`/`k`, `$` and the line-wise jumps).
    pub(crate) fn move_to(&mut self, pos: Pos) {
        self.set_primary_cursor(pos);
        self.curswant = None;
    }

    /// [`Self::move_to`], but for a motion (`w`/`b`/`e`/`ge`/`gE`) whose own
    /// failure signal is landing back on `from` unmoved
    /// ([`motion::word_forward`] and its siblings' own doc comments) —
    /// Vim's own bell-on-failure, read back by [`crate::macros::play`] to
    /// abort a macro at exactly the key that couldn't move.
    pub(crate) fn move_to_or_fail(&mut self, from: Pos, to: Pos) {
        if to == from {
            self.command_failed = true;
        } else {
            self.move_to(to);
        }
    }

    /// Moves the cursor for a line-wise jump (`gg`, `G`, `N%`): without
    /// `'startofline'` it lands on the remembered display column `want`,
    /// which it keeps even when the line is too short to reach it (in
    /// Visual mode, one past the line's last char — see
    /// [`Self::visual_one_more_col`]); with `'startofline'`, on the first
    /// non-blank, which resets it.
    pub(crate) fn line_jump_to<B: TextBuffer + ?Sized>(
        &mut self,
        buf: &B,
        ctx: &HostContext,
        pos: Pos,
        want: usize,
    ) {
        if ctx.startofline {
            self.move_to(pos);
        } else {
            let col = self.visual_one_more_col(buf, ctx, pos.line, want);
            self.set_primary_cursor(Pos::new(pos.line, col));
            self.curswant = Some(want);
        }
    }

    /// `_`/`+`/`<CR>` (`down`) and `-`: `count` lines down/up, onto the
    /// first non-blank. No move when already on the last/first line.
    pub(crate) fn move_to_line_start<B: TextBuffer>(
        &mut self,
        buf: &B,
        pos: Pos,
        count: usize,
        down: bool,
    ) {
        if let Some(line) = motion::line_offset(buf, pos.line, count, down) {
            self.move_to(motion::first_non_blank(buf, line));
        }
    }

    /// `j` (`down`) / `k`: `count` lines, keeping `curswant`. Fold-aware
    /// via [`HostContext::resolve_fold_query`]: a closed fold occupies
    /// exactly one visible row, so `j`/`k` step over its whole hidden body
    /// rather than landing inside it — [`scroll::next_visible_line`]/
    /// [`scroll::prev_visible_line`] in place of [`motion::line_offset`].
    /// No move at all when already on the last (`j`) or first (`k`) line,
    /// same as [`motion::vertical`].
    pub(crate) fn move_v<B: TextBuffer>(
        &mut self,
        buf: &B,
        ctx: &HostContext,
        count: usize,
        down: bool,
    ) {
        let want = self.curswant(buf, ctx);
        match self.vertical_target(buf, ctx, count, down) {
            Some(to) => self.set_primary_cursor(to),
            // Already at the buffer's last/first line — Vim's own
            // bell-on-failure, read back by a macro replay to abort
            // (`crate::macros`); this is what stops a self-referential
            // `j @a`-style recursive macro at a buffer edge instead of
            // recursing forever.
            None => self.command_failed = true,
        }
        self.curswant = Some(want);
    }

    /// Where [`Self::move_v`] lands, without moving — `None` when already
    /// on the last (`down`) or first line. The motion table's cursor-side
    /// `j`/`k` ([`operator::resolve_key`]).
    pub(crate) fn vertical_target<B: TextBuffer>(
        &self,
        buf: &B,
        ctx: &HostContext,
        count: usize,
        down: bool,
    ) -> Option<Pos> {
        let want = self.curswant(buf, ctx);
        let pos = self.primary_pos();
        let max_line = buf.line_count().saturating_sub(1);
        let can_move = if down {
            pos.line < max_line
        } else {
            pos.line > 0
        };
        if !can_move {
            return None;
        }
        let line = if down {
            scroll::next_visible_line(buf, ctx, pos.line, count)
        } else {
            scroll::prev_visible_line(ctx, pos.line, count)
        };
        let col = self.visual_one_more_col(buf, ctx, line, want);
        Some(Pos::new(line, col))
    }

    /// The column display column `want` lands on `line` for a cursor
    /// motion whose landing column comes from `want` — [`motion::col_for_display_col`],
    /// except that in Visual mode the cursor may rest one past a line's
    /// last char (Vim's `coladvance` with `'selection'` inclusive), so a
    /// selection keeps its column across a shorter row instead of
    /// collapsing onto that row's last char. Shared by [`Self::vertical_target`]'s
    /// `j`/`k` and [`Self::line_jump_to`]'s `gg`/`G`/`N%`.
    fn visual_one_more_col<B: TextBuffer + ?Sized>(
        &self,
        buf: &B,
        ctx: &HostContext,
        line: usize,
        want: usize,
    ) -> usize {
        let mut col = motion::col_for_display_col(buf, ctx, line, want);
        if matches!(self.mode, Mode::Visual(_)) {
            let len = buf.line_len(line);
            if col + 1 == len && motion::display_col(buf, ctx, Pos::new(line, len)) <= want {
                col = len;
            }
        }
        col
    }

    /// `Ctrl-D`/`Ctrl-U`: Vim's `'scroll'` option — an explicit count sets
    /// (and remembers) how many lines to scroll; otherwise this is either
    /// whatever a prior `Ctrl-D`/`Ctrl-U` last set, or half the window.
    fn effective_scroll(&mut self, ctx: &HostContext, explicit: Option<usize>) -> usize {
        if let Some(n) = explicit {
            self.remembered_scroll = Some(n);
            return n;
        }
        self.remembered_scroll
            .unwrap_or_else(|| scroll::half_window(ctx))
    }

    /// `Ctrl-D`/`Ctrl-U`: scroll the viewport and move the cursor by the
    /// same number of visible rows (positive `delta` = `Ctrl-D`).
    pub(crate) fn ctrl_d_u<B: TextBuffer>(
        &mut self,
        buf: &B,
        ctx: &HostContext,
        explicit: Option<usize>,
        down: bool,
    ) {
        let n = self.effective_scroll(ctx, explicit) as isize;
        let delta = if down { n } else { -n };
        let (top, line) =
            scroll::scroll_and_move_by(buf, ctx, self.scroll_top, self.primary_pos().line, delta);
        self.scroll_top = top;
        let want = self.curswant(buf, ctx);
        let to = motion::line_jump(buf, ctx, line, want);
        self.line_jump_to(buf, ctx, to, want);
    }

    /// `Ctrl-F`: `count` full pages forward, each landing on the next
    /// page's own two-line overlap — a count past the end just clamps at
    /// the last page, same as a single `Ctrl-F` already there. Stops as
    /// soon as a page lands on the same top it started from (already at
    /// the last page), so a huge typed count (`99999999999999<C-f>`)
    /// returns immediately instead of spinning through the rest of it for
    /// no further movement.
    pub(crate) fn ctrl_f<B: TextBuffer>(&mut self, buf: &B, ctx: &HostContext, count: usize) {
        let mut line = self.primary_pos().line;
        for _ in 0..count {
            let (top, next_line) = scroll::page_down(buf, ctx, self.scroll_top);
            let moved = top != self.scroll_top;
            self.scroll_top = top;
            line = next_line;
            if !moved {
                break;
            }
        }
        let want = self.curswant(buf, ctx);
        let to = motion::line_jump(buf, ctx, line, want);
        self.line_jump_to(buf, ctx, to, want);
    }

    /// `Ctrl-B`: `count` full pages backward — a count past the top just
    /// clamps at the first page, same as a single `Ctrl-B` already there.
    pub(crate) fn ctrl_b<B: TextBuffer>(&mut self, buf: &B, ctx: &HostContext, count: usize) {
        let mut moved = false;
        let mut line = self.primary_pos().line;
        for _ in 0..count {
            match scroll::page_up(buf, ctx, self.scroll_top) {
                Some((top, next_line)) => {
                    self.scroll_top = top;
                    line = next_line;
                    moved = true;
                }
                None => break,
            }
        }
        if moved {
            let want = self.curswant(buf, ctx);
            let to = motion::line_jump(buf, ctx, line, want);
            self.line_jump_to(buf, ctx, to, want);
        }
    }

    /// `Ctrl-E`/`Ctrl-Y`: scroll `count` lines (positive `delta` =
    /// `Ctrl-E`), pulling the cursor back into view only if the scroll
    /// pushed it out.
    pub(crate) fn ctrl_e_y<B: TextBuffer>(
        &mut self,
        buf: &B,
        ctx: &HostContext,
        count: usize,
        down: bool,
    ) {
        let delta = if down { 1 } else { -1 };
        let (top, line) = scroll::scroll_viewport_with_cursor(
            buf,
            ctx,
            self.scroll_top,
            self.primary_pos().line,
            delta,
            count,
        );
        self.scroll_top = top;
        if line != self.primary_pos().line {
            let want = self.curswant(buf, ctx);
            let to = motion::line_jump(buf, ctx, line, want);
            self.line_jump_to(buf, ctx, to, want);
        }
    }

    /// `H`: the `count`th line from the top of the window.
    pub(crate) fn motion_h<B: TextBuffer>(&mut self, buf: &B, ctx: &HostContext, count: usize) {
        let target = scroll::screen_top_target(buf, ctx, self.scroll_top, count);
        let want = self.curswant(buf, ctx);
        self.record_jump(self.primary_pos(), target);
        let to = motion::line_jump(buf, ctx, target, want);
        self.line_jump_to(buf, ctx, to, want);
    }

    /// `M`: the middle of the lines actually visible. Unlike `H`/`L`, a
    /// count is accepted (so it doesn't leak into the next command) but
    /// ignored, matching Vim.
    pub(crate) fn motion_m<B: TextBuffer>(&mut self, buf: &B, ctx: &HostContext) {
        let target = scroll::middle_visible_line(buf, ctx, self.scroll_top);
        let want = self.curswant(buf, ctx);
        self.record_jump(self.primary_pos(), target);
        let to = motion::line_jump(buf, ctx, target, want);
        self.line_jump_to(buf, ctx, to, want);
    }

    /// `L`: the `count`th line from the bottom of the window.
    pub(crate) fn motion_l<B: TextBuffer>(&mut self, buf: &B, ctx: &HostContext, count: usize) {
        let target = scroll::screen_bottom_target(buf, ctx, self.scroll_top, count);
        let want = self.curswant(buf, ctx);
        self.record_jump(self.primary_pos(), target);
        let to = motion::line_jump(buf, ctx, target, want);
        self.line_jump_to(buf, ctx, to, want);
    }

    /// `zt`/`zz`/`zb` and their first-non-blank `z<CR>`/`z.`/`z-` forms:
    /// scrolls the window so the cursor's line sits at `landing`, without
    /// moving the cursor itself (plain `zt`/`zz`/`zb`) or onto the line's
    /// first non-blank (`first_non_blank`).
    fn scroll_cursor_to<B: TextBuffer>(
        &mut self,
        buf: &B,
        ctx: &HostContext,
        landing: ZLanding,
        first_non_blank: bool,
    ) {
        let line = self.primary_pos().line;
        self.scroll_top = match landing {
            ZLanding::Top => scroll::scroll_cursor_top(line),
            ZLanding::Center => scroll::scroll_cursor_center(ctx, line),
            ZLanding::Bottom => scroll::scroll_cursor_bottom(ctx, line),
        };
        if first_non_blank {
            self.move_to(motion::first_non_blank(buf, line));
        }
    }

    /// `zh`/`zl`: scrolls [`Self::scroll_left`] `count` display columns
    /// left/right and pulls the cursor onto the new viewport if the scroll
    /// left it off-screen (vimcode's `scroll_left_by`/`scroll_right_by`'s
    /// own trailing `clamp_cursor_to_horizontal_viewport` call) — without
    /// that, a host that re-derives its scroll from the cursor on every
    /// key would immediately scroll back and undo this.
    fn scroll_h_by<B: TextBuffer>(
        &mut self,
        buf: &B,
        ctx: &HostContext,
        count: usize,
        right: bool,
    ) {
        self.scroll_left = if right {
            scroll::scroll_right_by(self.scroll_left, count)
        } else {
            scroll::scroll_left_by(self.scroll_left, count)
        };
        self.clamp_cursor_to_scroll_left(buf, ctx);
    }

    /// `zH`/`zL`: [`Self::scroll_h_by`], stepping half a screen width
    /// regardless of any count typed before it, same as real Vim.
    fn scroll_h_half_screen<B: TextBuffer>(&mut self, buf: &B, ctx: &HostContext, right: bool) {
        self.scroll_left = if right {
            scroll::scroll_right_half_screen(ctx, self.scroll_left)
        } else {
            scroll::scroll_left_half_screen(ctx, self.scroll_left)
        };
        self.clamp_cursor_to_scroll_left(buf, ctx);
    }

    /// Moves the cursor's column onto the horizontal viewport at
    /// [`Self::scroll_left`] — [`scroll::clamp_display_col_to_horizontal_viewport`]'s
    /// engine-side half, converting back from a display column to the
    /// buffer column a tab or wide character may make it differ from.
    fn clamp_cursor_to_scroll_left<B: TextBuffer>(&mut self, buf: &B, ctx: &HostContext) {
        let pos = self.primary_pos();
        let display_col = motion::display_col(buf, ctx, pos);
        let clamped =
            scroll::clamp_display_col_to_horizontal_viewport(ctx, self.scroll_left, display_col);
        if clamped != display_col {
            let col = motion::col_for_display_col(buf, ctx, pos.line, clamped);
            self.move_to(Pos::new(pos.line, col));
        }
    }

    /// Inserts `c` (a single character, or `'\n'` for a newline) at the
    /// cursor, moving it to just after what was inserted.
    pub(crate) fn insert_char<B: TextBuffer>(&mut self, buf: &mut B, c: char) {
        let pos = self.primary_pos();
        let mut text = String::new();
        text.push(c);
        if buf.apply(Edit::insert(pos, text)).is_err() {
            return;
        }
        let new_pos = if c == '\n' {
            Pos::new(pos.line + 1, 0)
        } else {
            Pos::new(pos.line, pos.col + 1)
        };
        self.set_primary_cursor(new_pos);
    }

    /// Applies vim's `<Esc>` cursor policy when leaving Insert/Replace
    /// mode: the cursor steps one column left (`:h i_<Esc>`), unless it is
    /// already at column 0, and is then clamped to the line's last column
    /// — Normal mode never leaves the cursor past the end of the line.
    pub(crate) fn clamp_cursor_to_normal<B: TextBuffer>(&mut self, buf: &B) {
        let pos = self.primary_pos();
        let max_col = buf.line_len(pos.line).saturating_sub(1);
        let col = pos.col.saturating_sub(1).min(max_col);
        self.move_to(Pos::new(pos.line, col));
    }

    /// Clamps the cursor's column to the line's last column without
    /// stepping it left — `Ctrl-O`'s entry into its one-shot Normal-mode
    /// command, which (unlike `<Esc>`) doesn't move the cursor, only
    /// reapplies Normal mode's "never past the end of the line" rule to
    /// wherever Insert mode's cursor (which may sit one past it) already
    /// is.
    pub(crate) fn clamp_col_to_line<B: TextBuffer>(&mut self, buf: &B) {
        let pos = self.primary_pos();
        let max_col = buf.line_len(pos.line).saturating_sub(1);
        self.move_to(Pos::new(pos.line, pos.col.min(max_col)));
    }

    /// [`MarkTable::record_jump`] with this engine's own [`Self::document_id`]
    /// as the position's document — every in-buffer motion that pushes a
    /// jump-list entry (`G`, `%`, `(`/`)`, `{`/`}`, `gg`, `H`/`M`/`L`, …) is
    /// leaving *this* engine's current document, so that's always the id
    /// `from` is tagged with.
    pub(crate) fn record_jump(&mut self, from: Pos, dest_line: usize) {
        self.marks
            .record_jump(from, dest_line, self.document_id.clone());
    }

    /// `` `{name} ``/`'{name}`: jumps to the mark `name` names, linewise
    /// (onto its line's first non-blank) unless `exact`. A no-op when
    /// `name` names nothing (`:h 'z`'s "mark not set" — this crate reports
    /// it by simply not moving, rather than an error effect).
    ///
    /// `name` uppercase and recorded in a document other than
    /// [`Self::document_id`]'s current value doesn't move the cursor at
    /// all: it records a jump-list entry for leaving the current document
    /// at `pos`, then returns [`Effect::Jump`] (`exact`) or
    /// [`Effect::JumpLinewise`] (not `exact`) naming the mark's own
    /// document for the host to switch to — `buf` has nothing to clamp the
    /// target against, or resolve its first non-blank from, since it's a
    /// different document's buffer; the host finishes that once it knows
    /// the destination. A lowercase mark never reaches this branch at all:
    /// [`Self::resolve_mark_with_doc`] only ever resolves one to a
    /// position set in [`Self::document_id`]'s own current document (see
    /// [`crate::marks`]'s own module doc), so a lowercase mark named in a
    /// document other than this one is indistinguishable from one never
    /// set. Every other case (a lowercase mark, or an uppercase one
    /// recorded in the document still open) moves the cursor locally the
    /// same way a motion does; an uppercase mark still returns
    /// [`Effect::Jump`] even then (naming the current document), since a
    /// host may want to react to an explicit global-mark jump regardless
    /// of whether it crossed a file.
    pub(crate) fn jump_to_mark<B: TextBuffer>(
        &mut self,
        buf: &B,
        name: char,
        exact: bool,
    ) -> Vec<Effect> {
        let Some((target, mark_doc)) = self.resolve_mark_with_doc(name) else {
            return Vec::new();
        };
        let pos = self.primary_pos();
        if name.is_ascii_uppercase() && mark_doc != self.document_id {
            self.marks
                .record_cross_file_jump(pos, self.document_id.clone());
            return vec![if exact {
                Effect::Jump {
                    file: mark_doc,
                    pos: target,
                }
            } else {
                Effect::JumpLinewise {
                    file: mark_doc,
                    pos: target,
                }
            }];
        }
        let dest = if exact {
            target
        } else {
            let line = target.line.min(buf.line_count().saturating_sub(1));
            motion::first_non_blank(buf, line)
        };
        let dest = self.clamp_to_buffer(buf, dest);
        self.record_jump(pos, dest.line);
        self.move_to(dest);
        if name.is_ascii_uppercase() {
            vec![Effect::Jump {
                file: None,
                pos: dest,
            }]
        } else {
            Vec::new()
        }
    }

    /// Resolves any mark name a motion can jump to: every name
    /// [`MarkTable::get`] owns, plus `^` — [`Self::last_insert_left_pos`],
    /// which this engine already tracks for `gi` and so doesn't duplicate
    /// into [`MarkTable`]. Drops the document a named mark may carry — a
    /// caller that needs to tell a same-document mark apart from a
    /// cross-file one reads [`Self::resolve_mark_with_doc`] instead.
    pub(crate) fn resolve_mark(&self, name: char) -> Option<Pos> {
        self.resolve_mark_with_doc(name).map(|(pos, _)| pos)
    }

    /// Like [`Self::resolve_mark`], but also returns the document identity
    /// recorded alongside a named mark (`a`-`z`/`A`-`Z`) — `None` for `^`
    /// and every mark [`MarkTable`] itself never tags with a document.
    pub(crate) fn resolve_mark_with_doc(&self, name: char) -> Option<(Pos, Option<String>)> {
        if name == '^' {
            return self.last_insert_left_pos.map(|pos| (pos, None));
        }
        self.marks.get_with_doc(name, self.document_id.as_deref())
    }

    /// Clamps `pos` into `buf`'s current bounds — a mark/jump-list/
    /// change-list entry can still name a line or column the buffer no
    /// longer has (the line was deleted outright rather than just
    /// shifted, say), the same defensive clamp every other line-wise jump
    /// in this module already applies.
    pub(crate) fn clamp_to_buffer<B: TextBuffer>(&self, buf: &B, pos: Pos) -> Pos {
        let line = pos.line.min(buf.line_count().saturating_sub(1));
        let col = pos.col.min(buf.line_len(line).saturating_sub(1));
        Pos::new(line, col)
    }

    /// `Ctrl-O` (`forward == false`) / `Ctrl-I` (`forward == true`),
    /// repeated `count` times — stops early once the jump list has
    /// nothing further in that direction, same as Vim's own "already at
    /// oldest/newest" behaviour, or once an entry names a document other
    /// than [`Self::document_id`]'s current value: that one returns
    /// [`Effect::Jump`] for the host to switch documents, and any further
    /// repeats of the same `Ctrl-O`/`Ctrl-I` are left for the next key —
    /// this engine's own jump list has nothing further to walk until the
    /// host's switch actually lands and a later key re-enters here.
    fn jump_list_navigate<B: TextBuffer>(
        &mut self,
        buf: &B,
        count: usize,
        forward: bool,
    ) -> Vec<Effect> {
        for _ in 0..count.max(1) {
            let current = self.primary_pos();
            let target = if forward {
                self.marks.jump_forward()
            } else {
                self.marks.jump_back(current, self.document_id.clone())
            };
            match target {
                Some((to, doc)) if doc == self.document_id => {
                    self.move_to(self.clamp_to_buffer(buf, to));
                }
                Some((to, doc)) => return vec![Effect::Jump { file: doc, pos: to }],
                None => break,
            }
        }
        Vec::new()
    }

    /// `g;` (`forward == false`) / `g,` (`forward == true`), repeated
    /// `count` times.
    fn change_list_navigate<B: TextBuffer>(&mut self, buf: &B, count: usize, forward: bool) {
        for _ in 0..count.max(1) {
            let target = if forward {
                self.marks.change_forward()
            } else {
                self.marks.change_back()
            };
            match target {
                Some(to) => self.move_to(self.clamp_to_buffer(buf, to)),
                None => break,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quadraui_text::VecBuffer;

    #[test]
    fn ctrl_f_with_a_huge_count_stops_once_it_reaches_the_last_page() {
        // A 20-digit typed count (`99999999999999999999<C-f>`) must not
        // spin through billions of no-op page-downs once it's already at
        // the last page — `ctrl_f` breaks out as soon as a page lands on
        // the same `scroll_top` it started from. This test finishing at
        // all (rather than timing out) is the assertion.
        let buf = VecBuffer::from_text(
            &(0..10)
                .map(|i| format!("l{i}"))
                .collect::<Vec<_>>()
                .join("\n"),
        );
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.ctrl_f(&buf, &ctx, usize::MAX);
        assert_eq!(engine.scroll_top, buf.line_count() - 1);
    }

    #[test]
    fn register_reads_back_what_handle_key_mod_just_wrote() {
        let mut buf = VecBuffer::from_text("hello world");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        assert_eq!(engine.register('"'), None);

        engine.handle_key(&mut buf, &ctx, Key::Char('y'));
        engine.handle_key(&mut buf, &ctx, Key::Char('y'));
        assert_eq!(
            engine.register('"'),
            Some(("hello world\n".to_string(), true))
        );
    }

    #[test]
    fn pending_count_and_keys_report_a_mid_chord_count_and_operator() {
        let mut buf = VecBuffer::from_text("hello world");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        assert_eq!(engine.pending_count(), None);
        assert!(engine.pending_keys().is_empty());

        engine.handle_key(&mut buf, &ctx, Key::Char('2'));
        assert_eq!(engine.pending_count(), Some(2));
        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        assert_eq!(
            engine.pending_keys(),
            &[
                (Key::Char('2'), Modifiers::default()),
                (Key::Char('d'), Modifiers::default()),
            ]
        );
    }

    #[test]
    fn pending_register_reports_a_named_register_still_waiting_on_its_command() {
        let mut buf = VecBuffer::from_text("hello world");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('"'));
        engine.handle_key(&mut buf, &ctx, Key::Char('a'));
        assert_eq!(engine.pending_register(), Some('a'));
        engine.handle_key(&mut buf, &ctx, Key::Char('y'));
        engine.handle_key(&mut buf, &ctx, Key::Char('y'));
        assert_eq!(engine.pending_register(), None);
        assert_eq!(
            engine.register('a'),
            Some(("hello world\n".to_string(), true))
        );
    }

    #[test]
    fn recording_register_reports_the_in_progress_macro_name() {
        let mut buf = VecBuffer::from_text("hello");
        let ctx = HostContext::default();
        let mut reg = register::EngineRegisters::default();
        let mut engine = VimEngine::new();
        assert_eq!(engine.recording_register(), None);

        engine.handle_key_mod_with_registers(
            &mut buf,
            &ctx,
            &mut reg,
            Key::Char('q'),
            Modifiers::default(),
        );
        engine.handle_key_mod_with_registers(
            &mut buf,
            &ctx,
            &mut reg,
            Key::Char('A'),
            Modifiers::default(),
        );
        assert_eq!(engine.recording_register(), Some('A'));

        engine.handle_key_mod_with_registers(
            &mut buf,
            &ctx,
            &mut reg,
            Key::Char('l'),
            Modifiers::default(),
        );
        engine.handle_key_mod_with_registers(
            &mut buf,
            &ctx,
            &mut reg,
            Key::Char('q'),
            Modifiers::default(),
        );
        assert_eq!(engine.recording_register(), None);
    }

    #[test]
    fn last_search_accessors_report_the_pattern_and_direction() {
        let mut buf = VecBuffer::from_text("foo bar foo");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        assert_eq!(engine.last_search_pattern(), "");

        engine.submit_search(&mut buf, &ctx, "bar", true, 1);
        assert_eq!(engine.last_search_pattern(), "bar");
        assert!(engine.last_search_forward());

        engine.submit_search(&mut buf, &ctx, "foo", false, 1);
        assert_eq!(engine.last_search_pattern(), "foo");
        assert!(!engine.last_search_forward());
    }

    #[test]
    fn has_last_change_becomes_true_once_a_change_completes() {
        let mut buf = VecBuffer::from_text("hello world");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        assert!(!engine.has_last_change());
        engine.handle_key(&mut buf, &ctx, Key::Char('x'));
        assert!(engine.has_last_change());
    }

    #[test]
    fn marks_accessor_lists_every_named_mark_with_its_document() {
        let mut buf = VecBuffer::from_text("a\nb\nc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.set_document_id(Some("doc-1".to_string()));
        engine.handle_key(&mut buf, &ctx, Key::Char('m'));
        engine.handle_key(&mut buf, &ctx, Key::Char('a'));
        assert_eq!(engine.mark('a'), Some(Pos::new(0, 0)));
        let entries: Vec<_> = engine.marks().collect();
        assert_eq!(entries, vec![('a', Pos::new(0, 0), Some("doc-1"))]);
    }

    #[test]
    fn jump_list_accessor_reports_entries_and_the_current_index() {
        let mut buf = VecBuffer::from_text("a\nb\nc\nd");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        assert!(engine.jump_list().is_empty());

        engine.handle_key(&mut buf, &ctx, Key::Char('G'));
        assert_eq!(engine.jump_list(), &[(Pos::new(0, 0), None)]);
        assert_eq!(engine.jump_list_index(), 1);
    }

    #[test]
    fn a_global_mark_set_in_one_document_jumps_across_to_another() {
        let mut buf = VecBuffer::from_text("a\nb\nc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.set_document_id(Some("doc-1".to_string()));
        engine.handle_key(&mut buf, &ctx, Key::Char('m'));
        engine.handle_key(&mut buf, &ctx, Key::Char('A'));

        // The host now shows a different document through the same engine
        // (a view's own document swap, keeping its keymap/engine alive).
        engine.set_document_id(Some("doc-2".to_string()));
        engine.handle_key(&mut buf, &ctx, Key::Char('`'));
        let effects = engine.handle_key(&mut buf, &ctx, Key::Char('A'));
        assert_eq!(
            effects,
            vec![Effect::Jump {
                file: Some("doc-1".to_string()),
                pos: Pos::new(0, 0),
            }]
        );
    }

    #[test]
    fn a_linewise_global_mark_jump_across_documents_reports_jump_linewise() {
        // `'A` (apostrophe, linewise) across documents can't resolve its
        // own first non-blank here — there's no buffer for doc 1 to read
        // yet — so it reports `Effect::JumpLinewise` rather than
        // `Effect::Jump`, leaving that to whichever host finishes the
        // jump once it knows the destination document.
        let mut buf = VecBuffer::from_text("a\nb\nc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.set_document_id(Some("doc-1".to_string()));
        engine.handle_key(&mut buf, &ctx, Key::Char('m'));
        engine.handle_key(&mut buf, &ctx, Key::Char('A'));

        engine.set_document_id(Some("doc-2".to_string()));
        engine.handle_key(&mut buf, &ctx, Key::Char('\''));
        let effects = engine.handle_key(&mut buf, &ctx, Key::Char('A'));
        assert_eq!(
            effects,
            vec![Effect::JumpLinewise {
                file: Some("doc-1".to_string()),
                pos: Pos::new(0, 0),
            }]
        );
    }

    #[test]
    fn a_lowercase_mark_resolved_against_another_document_does_not_move() {
        // `ma` in doc 1, switch to doc 2, type `` `a `` — doc 1's `a` must
        // not resolve against doc 2's buffer (Vim's lowercase marks belong
        // to their own buffer, not the window).
        let mut buf1 = VecBuffer::from_text("a\nb\nc");
        let mut buf2 = VecBuffer::from_text("x\ny\nz");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.set_document_id(Some("doc-1".to_string()));
        engine.handle_key(&mut buf1, &ctx, Key::Char('m'));
        engine.handle_key(&mut buf1, &ctx, Key::Char('a'));

        engine.set_document_id(Some("doc-2".to_string()));
        engine.handle_key(&mut buf2, &ctx, Key::Char('l'));
        let before = engine.primary_pos();
        engine.handle_key(&mut buf2, &ctx, Key::Char('`'));
        let effects = engine.handle_key(&mut buf2, &ctx, Key::Char('a'));
        assert_eq!(effects, Vec::new());
        assert_eq!(engine.primary_pos(), before);
    }

    #[test]
    fn an_edit_in_another_document_does_not_move_or_drop_a_global_mark() {
        let mut buf1 = VecBuffer::from_text("a\nb\nc");
        let mut buf2 = VecBuffer::from_text("x\ny\nz");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();

        // `mA` in doc 1, on line 0.
        engine.set_document_id(Some("doc-1".to_string()));
        engine.handle_key(&mut buf1, &ctx, Key::Char('m'));
        engine.handle_key(&mut buf1, &ctx, Key::Char('A'));

        // Switch to doc 2 and delete its own line 0 (`ggdd`) — the same
        // line number `A` sits on in doc 1, so an edit that doesn't filter
        // by document would shift or drop it outright.
        engine.set_document_id(Some("doc-2".to_string()));
        engine.handle_key(&mut buf2, &ctx, Key::Char('g'));
        engine.handle_key(&mut buf2, &ctx, Key::Char('g'));
        engine.handle_key(&mut buf2, &ctx, Key::Char('d'));
        engine.handle_key(&mut buf2, &ctx, Key::Char('d'));
        assert_eq!(buf2.text(), "y\nz");

        // Back in doc 1, `` `A `` must still land where it was set.
        engine.set_document_id(Some("doc-1".to_string()));
        assert_eq!(engine.mark('A'), Some(Pos::new(0, 0)));
        engine.handle_key(&mut buf1, &ctx, Key::Char('`'));
        let effects = engine.handle_key(&mut buf1, &ctx, Key::Char('A'));
        assert_eq!(
            effects,
            vec![Effect::Jump {
                file: None,
                pos: Pos::new(0, 0),
            }]
        );
    }

    #[test]
    fn push_jump_records_a_host_jump_in_the_jump_list_and_pcmark() {
        let mut buf = VecBuffer::from_text("a\nb\nc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.set_document_id(Some("doc-1".to_string()));

        // The host moves the cursor itself (its own `/` prompt), telling
        // the engine through `push_jump`; `j`/`j` stand in for that move.
        engine.push_jump(Pos::new(0, 0), Pos::new(2, 0));
        engine.handle_key(&mut buf, &ctx, Key::Char('j'));
        engine.handle_key(&mut buf, &ctx, Key::Char('j'));
        assert_eq!(
            engine.jump_list(),
            &[(Pos::new(0, 0), Some("doc-1".to_string()))]
        );

        engine.handle_key(&mut buf, &ctx, Key::Char('`'));
        engine.handle_key(&mut buf, &ctx, Key::Char('`'));
        assert_eq!(engine.primary_pos(), Pos::new(0, 0));
    }

    #[test]
    fn drives_insert_escape_count_delete_and_motions() {
        let mut buf = VecBuffer::new();
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        let mut mode_changes = Vec::new();

        // `i`
        for effect in engine.handle_key(&mut buf, &ctx, Key::Char('i')) {
            mode_changes.push(effect);
        }
        assert_eq!(engine.mode(), Mode::Insert);

        // Type "ab\ncd".
        for c in "ab".chars() {
            engine.handle_key(&mut buf, &ctx, Key::Char(c));
        }
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Enter));
        for c in "cd".chars() {
            engine.handle_key(&mut buf, &ctx, Key::Char(c));
        }
        assert_eq!(buf.text(), "ab\ncd");
        assert_eq!(
            engine.selections().primary(),
            &Selection::cursor(Pos::new(1, 2))
        );

        // `<Esc>`
        for effect in engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Escape)) {
            mode_changes.push(effect);
        }
        assert_eq!(engine.mode(), Mode::Normal);
        assert_eq!(
            engine.selections().primary(),
            &Selection::cursor(Pos::new(1, 1))
        );

        // `2x` on "cd" (len 2): only one char ('d') remains from col 1.
        engine.handle_key(&mut buf, &ctx, Key::Char('2'));
        engine.handle_key(&mut buf, &ctx, Key::Char('x'));
        assert_eq!(buf.text(), "ab\nc");
        assert_eq!(
            engine.selections().primary(),
            &Selection::cursor(Pos::new(1, 0))
        );

        // `h` at col 0 is a no-op (default 'whichwrap' doesn't include `h`).
        engine.handle_key(&mut buf, &ctx, Key::Char('h'));
        assert_eq!(engine.selections().primary().head, Pos::new(1, 0));

        // `k` up to "ab", clamped into its columns.
        engine.handle_key(&mut buf, &ctx, Key::Char('k'));
        assert_eq!(engine.selections().primary().head, Pos::new(0, 0));

        // `l` right onto 'b'.
        engine.handle_key(&mut buf, &ctx, Key::Char('l'));
        assert_eq!(engine.selections().primary().head, Pos::new(0, 1));

        // `j` down to "c" (len 1), clamped to its only column.
        engine.handle_key(&mut buf, &ctx, Key::Char('j'));
        assert_eq!(engine.selections().primary().head, Pos::new(1, 0));

        assert_eq!(buf.text(), "ab\nc");
        assert_eq!(
            mode_changes,
            vec![
                Effect::UndoGroupBegin,
                Effect::ModeChanged("Insert".to_string()),
                Effect::UndoGroupEnd,
                Effect::ModeChanged("Normal".to_string()),
            ]
        );
    }

    #[test]
    fn x_with_count_clamps_to_end_of_line() {
        let mut buf = VecBuffer::from_text("abcdef");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('l'));
        engine.handle_key(&mut buf, &ctx, Key::Char('l'));
        assert_eq!(engine.selections().primary().head, Pos::new(0, 2));

        engine.handle_key(&mut buf, &ctx, Key::Char('2'));
        engine.handle_key(&mut buf, &ctx, Key::Char('x'));
        assert_eq!(buf.text(), "abef");
        assert_eq!(engine.selections().primary().head, Pos::new(0, 2));
    }

    /// `` d`a `` — an unrecognised operator motion whose own key (`` ` ``)
    /// always wants one more key in Normal mode: the whole three-key
    /// attempt cancels together, so `a` is swallowed as `` ` ``'s own
    /// (discarded) argument rather than running fresh as "insert after
    /// the cursor".
    #[test]
    fn backtick_as_an_unknown_operator_motion_swallows_its_argument() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        engine.handle_key(&mut buf, &ctx, Key::Char('`'));
        engine.handle_key(&mut buf, &ctx, Key::Char('a'));
        assert_eq!(buf.text(), "abc");
        assert_eq!(engine.mode(), Mode::Normal);
        assert!(!engine.has_pending_normal_input());
    }

    /// `zfjdd` — `zf{motion}` is Vim's fold-create operator
    /// (`operator::Op::Fold`): `j` resolves the same way `d`/`y`/`c`'s own
    /// motion grammar does, landing the cursor on the new fold's header
    /// (the range's own start, unchanged here since the cursor started
    /// there) and returning an [`Effect::Fold`] for the host to carry
    /// out. With no host (this test's bare [`HostContext`] has no
    /// [`HostContext::hooks`]), nothing is actually hidden, so the
    /// following `dd` deletes only the line the cursor is on, same as it
    /// would with no fold at all.
    #[test]
    fn zfj_creates_a_fold_and_lands_on_its_header() {
        let mut buf = VecBuffer::from_text("abc\ndef");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('z'));
        engine.handle_key(&mut buf, &ctx, Key::Char('f'));
        let effects = engine.handle_key(&mut buf, &ctx, Key::Char('j'));
        assert_eq!(engine.selections().primary().head, Pos::new(0, 0));
        assert_eq!(
            effects,
            vec![Effect::Fold(FoldAction::Close {
                range: Range::new(Pos::new(0, 0), Pos::new(1, 0)),
            })]
        );
        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        assert_eq!(buf.text(), "def");
    }

    /// `2zfj` — the count typed before `z` is the fold operator's own
    /// count (`:h v_zf`'s `[count]z` prefix), multiplying with the
    /// motion's own the same way every other prefixed operator in this
    /// file does (`handle_operator_motion`'s `Counts { op, motion }`).
    /// `zf2jj` already covers the motion carrying its own count; this
    /// covers the count landing on `z` itself.
    #[test]
    fn two_zfj_multiplies_the_prefix_count_into_the_fold_range() {
        let mut buf = VecBuffer::from_text("abc\ndef\nghi");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('2'));
        engine.handle_key(&mut buf, &ctx, Key::Char('z'));
        engine.handle_key(&mut buf, &ctx, Key::Char('f'));
        let effects = engine.handle_key(&mut buf, &ctx, Key::Char('j'));
        assert_eq!(
            effects,
            vec![Effect::Fold(FoldAction::Close {
                range: Range::new(Pos::new(0, 0), Pos::new(2, 0)),
            })]
        );
    }

    fn ctx_with_window_width(window_width: usize) -> HostContext {
        HostContext {
            window_width,
            // `zh`/`zl`/`zH`/`zL`/`zs`/`ze` only run with `'wrap'` off
            // (`:h zh`); these tests exercise that behaviour, not the
            // wrapped-line no-op.
            wrap: false,
            ..HostContext::default()
        }
    }

    /// `zl`/`zh` scroll [`VimEngine::scroll_left`] by one column and pull
    /// the cursor back onto the new viewport, same as vimcode's own
    /// `ensure_cursor_visible` snap.
    #[test]
    fn zl_zh_scroll_one_column_and_pull_the_cursor_into_view() {
        let mut buf = VecBuffer::from_text("hello world");
        let ctx = ctx_with_window_width(5);
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('z'));
        engine.handle_key(&mut buf, &ctx, Key::Char('l'));
        assert_eq!(engine.scroll_left(), 1);
        assert_eq!(engine.selections().primary().head, Pos::new(0, 1));

        engine.handle_key(&mut buf, &ctx, Key::Char('z'));
        engine.handle_key(&mut buf, &ctx, Key::Char('h'));
        assert_eq!(engine.scroll_left(), 0);
    }

    /// `3zl` scrolls by the count typed before `z` rather than always one
    /// column.
    #[test]
    fn zl_takes_a_count() {
        let mut buf = VecBuffer::from_text("hello world");
        let ctx = ctx_with_window_width(5);
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('3'));
        engine.handle_key(&mut buf, &ctx, Key::Char('z'));
        engine.handle_key(&mut buf, &ctx, Key::Char('l'));
        assert_eq!(engine.scroll_left(), 3);
    }

    /// `zL`/`zH` scroll half the window width, ignoring any count typed
    /// before them.
    #[test]
    fn zl_capital_scrolls_half_the_window_width() {
        let mut buf = VecBuffer::from_text("hello world, this is a long line of text");
        let ctx = ctx_with_window_width(10);
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('z'));
        engine.handle_key(&mut buf, &ctx, Key::Char('L'));
        assert_eq!(engine.scroll_left(), 5);

        engine.handle_key(&mut buf, &ctx, Key::Char('z'));
        engine.handle_key(&mut buf, &ctx, Key::Char('H'));
        assert_eq!(engine.scroll_left(), 0);
    }

    /// `ze` puts the cursor's display column at the window's right edge;
    /// `zs` puts it at the left edge.
    #[test]
    fn zs_ze_put_the_cursor_at_the_window_edge() {
        let mut buf = VecBuffer::from_text("hello world");
        let ctx = ctx_with_window_width(5);
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('l'));
        engine.handle_key(&mut buf, &ctx, Key::Char('l'));
        engine.handle_key(&mut buf, &ctx, Key::Char('l'));
        engine.handle_key(&mut buf, &ctx, Key::Char('l'));
        engine.handle_key(&mut buf, &ctx, Key::Char('l'));
        engine.handle_key(&mut buf, &ctx, Key::Char('l'));
        // Cursor at column 6 ("w" of "world").
        engine.handle_key(&mut buf, &ctx, Key::Char('z'));
        engine.handle_key(&mut buf, &ctx, Key::Char('e'));
        assert_eq!(engine.scroll_left(), 2); // 6 - (5 - 1)

        engine.handle_key(&mut buf, &ctx, Key::Char('z'));
        engine.handle_key(&mut buf, &ctx, Key::Char('s'));
        assert_eq!(engine.scroll_left(), 6);
    }

    /// `zl`/`zh`/`zH`/`zL`/`zs`/`ze` only work when `'wrap'` is off
    /// (`:h zh`). With `'wrap'` on (the default), they leave the cursor
    /// and [`VimEngine::scroll_left`] untouched.
    #[test]
    fn z_horizontal_scroll_is_a_no_op_when_wrap_is_on() {
        let mut buf = VecBuffer::from_text("hello world");
        let ctx = HostContext {
            window_width: 5,
            ..HostContext::default()
        };
        assert!(ctx.wrap);
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('5'));
        engine.handle_key(&mut buf, &ctx, Key::Char('0'));
        engine.handle_key(&mut buf, &ctx, Key::Char('z'));
        engine.handle_key(&mut buf, &ctx, Key::Char('l'));
        assert_eq!(engine.scroll_left(), 0);
        assert_eq!(engine.selections().primary().head, Pos::new(0, 0));
    }

    /// Normal-mode `<PageDown>`/`<PageUp>` alias `Ctrl-F`/`Ctrl-B` exactly.
    #[test]
    fn page_down_up_alias_ctrl_f_ctrl_b() {
        let buf = VecBuffer::from_text(
            &(0..10)
                .map(|i| format!("l{i}"))
                .collect::<Vec<_>>()
                .join("\n"),
        );
        let ctx = HostContext::default();

        let mut via_ctrl = VimEngine::new();
        let mut buf_ctrl = buf.clone();
        via_ctrl.handle_key_mod(&mut buf_ctrl, &ctx, Key::Char('f'), Modifiers::CTRL);

        let mut via_named = VimEngine::new();
        let mut buf_named = buf.clone();
        via_named.handle_key(&mut buf_named, &ctx, Key::Named(NamedKey::PageDown));

        assert_eq!(via_ctrl.scroll_top(), via_named.scroll_top());
        assert_eq!(
            via_ctrl.selections().primary().head,
            via_named.selections().primary().head
        );

        via_ctrl.handle_key_mod(&mut buf_ctrl, &ctx, Key::Char('b'), Modifiers::CTRL);
        via_named.handle_key(&mut buf_named, &ctx, Key::Named(NamedKey::PageUp));
        assert_eq!(via_ctrl.scroll_top(), via_named.scroll_top());
    }

    /// `<Del>` in Normal mode is `x`'s alias: it deletes forward under the
    /// cursor, same count and register.
    #[test]
    fn del_aliases_x() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Delete));
        assert_eq!(buf.text(), "bc");
        assert_eq!(engine.selections().primary().head, Pos::new(0, 0));
    }

    /// `<Del>` takes a count the same way `x` does: `3<Del>` deletes three
    /// characters forward in one go, not one at a time.
    #[test]
    fn del_takes_a_count_like_x() {
        let mut buf = VecBuffer::from_text("abcdef");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('3'));
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Delete));
        assert_eq!(buf.text(), "def");
    }

    /// `<Del>` fills a named register the same way `x` does: `"a<Del>`
    /// deletes into register `a` instead of the unnamed register.
    #[test]
    fn del_fills_a_named_register_like_x() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('"'));
        engine.handle_key(&mut buf, &ctx, Key::Char('a'));
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Delete));
        assert_eq!(buf.text(), "bc");
        assert_eq!(engine.register('a'), Some(("a".to_string(), false)));
    }

    fn ctx_with_textwidth(tw: usize) -> HostContext {
        HostContext {
            textwidth: tw,
            ..HostContext::default()
        }
    }

    fn type_keys(engine: &mut VimEngine, buf: &mut VecBuffer, ctx: &HostContext, keys: &str) {
        for c in keys.chars() {
            engine.handle_key(buf, ctx, Key::Char(c));
        }
    }

    /// `gqap`/`gwap` take the full `ap` text object as their argument:
    /// `a` never runs as "append" and `p` never pastes the register `yy`
    /// filled. A paragraph already inside `'textwidth'` is left as is.
    #[test]
    fn gqap_and_gwap_consume_their_full_text_object_argument() {
        for op in ['q', 'w'] {
            let mut buf = VecBuffer::from_text("alpha beta\n\ngamma");
            let ctx = HostContext::default();
            let mut engine = VimEngine::new();
            type_keys(&mut engine, &mut buf, &ctx, "yy");
            let before = buf.text();
            type_keys(&mut engine, &mut buf, &ctx, &format!("g{op}ap"));
            assert_eq!(buf.text(), before, "g{op}ap must not edit or paste");
            assert_eq!(engine.mode(), Mode::Normal);
            assert!(!engine.has_pending_normal_input());
        }
    }

    /// `gqap` reflows only the cursor's paragraph, joining short lines and
    /// breaking long ones at `'textwidth'`; the blank line and the next
    /// paragraph are untouched, and the cursor lands on the first
    /// non-blank of the last formatted line.
    #[test]
    fn gqap_reflows_the_paragraph_to_textwidth() {
        let mut buf = VecBuffer::from_text("aa bb\ncc dd ee ff gg\n\nhh ii jj kk ll");
        let ctx = ctx_with_textwidth(8);
        let mut engine = VimEngine::new();
        type_keys(&mut engine, &mut buf, &ctx, "gqap");
        assert_eq!(buf.text(), "aa bb cc\ndd ee ff\ngg\n\nhh ii jj kk ll");
        assert_eq!(engine.selections().primary().head, Pos::new(3, 0));
    }

    /// `gqG` over several paragraphs keeps each blank separator line and
    /// formats every paragraph on its own.
    #[test]
    fn gq_keeps_blank_lines_between_paragraphs() {
        let mut buf = VecBuffer::from_text("aa\nbb\n\ncc\ndd");
        let ctx = ctx_with_textwidth(20);
        let mut engine = VimEngine::new();
        type_keys(&mut engine, &mut buf, &ctx, "gqG");
        assert_eq!(buf.text(), "aa bb\n\ncc dd");
        assert_eq!(engine.selections().primary().head, Pos::new(2, 0));
    }

    /// `gqw` is charwise as a motion but `gq` is always linewise: the
    /// whole line is formatted, not just the word.
    #[test]
    fn gq_with_a_charwise_motion_formats_whole_lines() {
        let mut buf = VecBuffer::from_text("one two three four");
        let ctx = ctx_with_textwidth(9);
        let mut engine = VimEngine::new();
        type_keys(&mut engine, &mut buf, &ctx, "gqw");
        assert_eq!(buf.text(), "one two\nthree\nfour");
    }

    /// `gww` is `gw`'s doubled line form, and `gw` leaves the cursor on
    /// the character it started on.
    #[test]
    fn gww_formats_the_line_and_keeps_the_cursor() {
        let mut buf = VecBuffer::from_text("one two three four");
        let ctx = ctx_with_textwidth(9);
        let mut engine = VimEngine::new();
        type_keys(&mut engine, &mut buf, &ctx, "llgww");
        assert_eq!(buf.text(), "one two\nthree\nfour");
        assert_eq!(engine.selections().primary().head, Pos::new(0, 2));
    }

    /// `2gqq` formats two lines; a word wider than `'textwidth'` sits on a
    /// line of its own rather than being split.
    #[test]
    fn counted_gqq_formats_count_lines_and_never_splits_a_word() {
        let mut buf = VecBuffer::from_text("a\nabcdefghij b\nc");
        let ctx = ctx_with_textwidth(4);
        let mut engine = VimEngine::new();
        type_keys(&mut engine, &mut buf, &ctx, "2gqq");
        assert_eq!(buf.text(), "a\nabcdefghij\nb\nc");
    }

    /// `'joinspaces'` puts two spaces after a sentence end where `gq`
    /// joins two lines, the same rule `J` follows.
    #[test]
    fn gq_join_follows_joinspaces() {
        let mut buf = VecBuffer::from_text("End.\nNext");
        let ctx = HostContext {
            joinspaces: true,
            ..ctx_with_textwidth(40)
        };
        let mut engine = VimEngine::new();
        type_keys(&mut engine, &mut buf, &ctx, "gqj");
        assert_eq!(buf.text(), "End.  Next");
    }

    /// `'textwidth'` `0` falls back to the window width less one (Vim's
    /// rule), so a narrow window still wraps.
    #[test]
    fn gq_with_zero_textwidth_uses_the_window_width() {
        let mut buf = VecBuffer::from_text("aaaa bbbb cccc");
        let ctx = HostContext {
            window_width: 10,
            ..HostContext::default()
        };
        let mut engine = VimEngine::new();
        type_keys(&mut engine, &mut buf, &ctx, "gqq");
        assert_eq!(buf.text(), "aaaa bbbb\ncccc");
    }

    /// `gq` is one undoable change: it opens and closes its own undo
    /// group, and `.` repeats it on the next paragraph.
    #[test]
    fn gq_is_one_undo_step_and_dot_repeatable() {
        let mut buf = VecBuffer::from_text("aa bb cc\n\ndd ee ff");
        let ctx = ctx_with_textwidth(5);
        let mut engine = VimEngine::new();
        type_keys(&mut engine, &mut buf, &ctx, "gqa");
        let effects = engine.handle_key(&mut buf, &ctx, Key::Char('p'));
        assert!(effects.contains(&Effect::UndoGroupBegin));
        assert!(effects.contains(&Effect::UndoGroupEnd));
        assert_eq!(buf.text(), "aa bb\ncc\n\ndd ee ff");
        type_keys(&mut engine, &mut buf, &ctx, "G.");
        assert_eq!(buf.text(), "aa bb\ncc\n\ndd ee\nff");
    }

    /// Visual `gq` formats every line the selection touches, whatever its
    /// kind, and returns to Normal mode.
    #[test]
    fn visual_gq_formats_the_selected_lines() {
        let mut buf = VecBuffer::from_text("aa bb cc\ndd\nee ff gg");
        let ctx = ctx_with_textwidth(5);
        let mut engine = VimEngine::new();
        type_keys(&mut engine, &mut buf, &ctx, "vjgq");
        assert_eq!(buf.text(), "aa bb\ncc dd\nee ff gg");
        assert_eq!(engine.mode(), Mode::Normal);
        assert_eq!(engine.selections().primary().head, Pos::new(1, 0));
    }

    /// `zfapdd` — same shape as `zfjdd` above, but with a text-object
    /// argument instead of a plain motion: `zf`'s `ap` must not paste the
    /// unnamed register either, and the following `dd` still deletes
    /// exactly the line the cursor started on.
    #[test]
    fn zfap_as_an_unknown_z_command_swallows_its_text_object_argument() {
        let mut buf = VecBuffer::from_text("alpha beta\n\ngamma");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('y'));
        engine.handle_key(&mut buf, &ctx, Key::Char('y'));
        engine.handle_key(&mut buf, &ctx, Key::Char('z'));
        engine.handle_key(&mut buf, &ctx, Key::Char('f'));
        engine.handle_key(&mut buf, &ctx, Key::Char('a'));
        engine.handle_key(&mut buf, &ctx, Key::Char('p'));
        assert_eq!(engine.selections().primary().head, Pos::new(0, 0));
        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        assert_eq!(buf.text(), "\ngamma");
    }

    /// A `Ctrl`/`Alt`/`Cmd` chord while an operator is pending has no
    /// motion grammar of its own — `d<C-w>` must cancel `d` rather than
    /// run as `dw`.
    #[test]
    fn ctrl_chord_while_an_operator_is_pending_cancels_without_editing() {
        let mut buf = VecBuffer::from_text("abc def");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('w'), Modifiers::CTRL);
        assert_eq!(buf.text(), "abc def");
        assert!(!engine.has_pending_normal_input());

        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        engine.handle_key(&mut buf, &ctx, Key::Char('w'));
        assert_eq!(buf.text(), "def", "a plain `dw` still works afterwards");
    }

    /// macOS Option composing a printable character (`ns_key_to_uievent`
    /// sends it with `alt` set) and Windows AltGr composing one (seen as
    /// `Ctrl`+`Alt` together) must still run as that character's own
    /// unmodified Normal-mode binding — `{`/`}` still move by paragraph —
    /// rather than being swallowed as an unbound chord.
    #[test]
    fn alt_composed_punctuation_still_moves_by_paragraph_in_normal_mode() {
        for mods in [Modifiers::ALT, Modifiers::CTRL | Modifiers::ALT] {
            let mut buf = VecBuffer::from_text("a\n\nb\n\nc");
            let ctx = HostContext::default();
            let mut engine = VimEngine::new();
            engine.handle_key_mod(&mut buf, &ctx, Key::Char('}'), mods);
            assert_eq!(
                engine.selections().primary().head,
                Pos::new(1, 0),
                "{mods:?}+'}}' must still move by paragraph, not be swallowed"
            );
        }
    }

    /// `Alt`/`Cmd` held with an ASCII letter is still a real unbound chord
    /// (not composed text) even on the same two mod combinations above —
    /// `Cmd` never composes text at all, and plain `Alt`+letter is this
    /// crate's own no-binding shape, so both must still be swallowed.
    #[test]
    fn alt_or_cmd_with_a_letter_is_still_swallowed_as_a_chord() {
        for mods in [Modifiers::ALT, Modifiers::CMD] {
            let mut buf = VecBuffer::from_text("abc");
            let ctx = HostContext::default();
            let mut engine = VimEngine::new();
            engine.handle_key_mod(&mut buf, &ctx, Key::Char('w'), mods);
            assert_eq!(
                engine.selections().primary().head,
                Pos::new(0, 0),
                "{mods:?}+'w' must not run as a bare `w` motion"
            );
        }
    }

    /// `r<C-c>`/`r<C-[>` cancel `r`'s pending replacement the same way
    /// `<Esc>` does, rather than replacing the character under the cursor
    /// with the chord's own letter.
    #[test]
    fn r_ctrl_c_cancels_replace_without_editing() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('r'));
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('c'), ctrl_mods());
        assert_eq!(buf.text(), "abc");
        assert_eq!(engine.mode(), Mode::Normal);
    }

    #[test]
    fn mark_survives_a_reindent() {
        // `0ma>>`: `>>` deletes the line's old leading whitespace and
        // reinserts the new indent — a charwise delete that doesn't remove
        // the mark's whole line, so `a` is still set afterwards (`:h
        // mark-motions`: Vim only destroys a mark when its whole line is
        // deleted).
        let mut buf = VecBuffer::from_text("  ab\ncd");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('0'));
        engine.handle_key(&mut buf, &ctx, Key::Char('m'));
        engine.handle_key(&mut buf, &ctx, Key::Char('a'));
        engine.handle_key(&mut buf, &ctx, Key::Char('>'));
        engine.handle_key(&mut buf, &ctx, Key::Char('>'));
        assert!(engine.resolve_mark('a').is_some());
    }

    #[test]
    fn mark_survives_a_case_toggle() {
        // `ma~`: `~` deletes the toggled character before reinserting it
        // with its case flipped — the mark under the cursor is kept.
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('m'));
        engine.handle_key(&mut buf, &ctx, Key::Char('a'));
        engine.handle_key(&mut buf, &ctx, Key::Char('~'));
        assert_eq!(buf.text(), "Abc");
        assert!(engine.resolve_mark('a').is_some());
    }

    #[test]
    fn escape_cancels_an_operators_count_along_with_the_operator() {
        // `:h Esc`: `d2<Esc>` cancels the operator and its typed count
        // together, so the following `x` deletes one character, not two,
        // and `has_pending_normal_input` no longer reports a count.
        let mut buf = VecBuffer::from_text("abcdef");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();

        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        engine.handle_key(&mut buf, &ctx, Key::Char('2'));
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Escape));
        assert!(!engine.has_pending_normal_input());

        engine.handle_key(&mut buf, &ctx, Key::Char('x'));
        assert_eq!(buf.text(), "bcdef");
    }

    #[test]
    fn has_pending_normal_input_sees_a_pending_visual_find() {
        // `vf` leaves Visual mode waiting for `f`'s own target character —
        // a host that intercepts keys mid-command must see this the same
        // way it would see a Normal-mode `f` waiting for its target, so it
        // never steals the character meant for `f` (otherwise the `j` in
        // `vfj` would be read as a motion instead of `f`'s target).
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();

        engine.handle_key(&mut buf, &ctx, Key::Char('v'));
        assert!(!engine.has_pending_normal_input());
        engine.handle_key(&mut buf, &ctx, Key::Char('f'));
        assert!(engine.has_pending_normal_input());

        engine.handle_key(&mut buf, &ctx, Key::Char('c'));
        assert!(!engine.has_pending_normal_input());
    }

    #[test]
    fn h_and_l_wrap_across_lines_when_whichwrap_allows_it() {
        let mut buf = VecBuffer::from_text("ab\ncd");
        let ctx = HostContext {
            whichwrap: "h,l".to_string(),
            ..HostContext::default()
        };
        let mut engine = VimEngine::new();

        // `l` off the end of "ab" wraps to the start of "cd".
        engine.handle_key(&mut buf, &ctx, Key::Char('l'));
        engine.handle_key(&mut buf, &ctx, Key::Char('l'));
        assert_eq!(engine.selections().primary().head, Pos::new(1, 0));

        // `h` at the start of "cd" wraps back to the end of "ab".
        engine.handle_key(&mut buf, &ctx, Key::Char('h'));
        assert_eq!(engine.selections().primary().head, Pos::new(0, 1));
    }

    #[test]
    fn notify_edit_shifts_cursor_after_a_host_originated_edit() {
        let mut engine = VimEngine::new();
        engine.set_primary_cursor(Pos::new(0, 10));

        // Host replaced columns 2..5 (3 chars) on line 0 with 2 chars: a
        // net shrink of 1, so a cursor after the edit moves back by 1.
        let range = Range::new(Pos::new(0, 2), Pos::new(0, 5));
        engine.notify_edit(&Edit::delete(range));
        engine.notify_edit(&Edit::insert(range.start, "ab"));
        assert_eq!(engine.selections().primary().head, Pos::new(0, 9));
    }

    #[test]
    fn notify_edit_collapses_a_cursor_inside_the_edited_span() {
        let mut engine = VimEngine::new();
        engine.set_primary_cursor(Pos::new(0, 3));

        let range = Range::new(Pos::new(0, 1), Pos::new(0, 5));
        engine.notify_edit(&Edit::delete(range));
        assert_eq!(engine.selections().primary().head, Pos::new(0, 1));
    }

    #[test]
    fn notify_edit_shifts_a_cursor_exactly_at_range_end() {
        let mut engine = VimEngine::new();
        // Cursor sits on the first character after the replaced span,
        // `range.end` being exclusive — it must move with that character,
        // not collapse into the replaced text.
        engine.set_primary_cursor(Pos::new(0, 5));

        // Host replaced columns 2..5 (3 chars) on line 0 with 2 chars.
        let range = Range::new(Pos::new(0, 2), Pos::new(0, 5));
        engine.notify_edit(&Edit::delete(range));
        engine.notify_edit(&Edit::insert(range.start, "ab"));
        assert_eq!(engine.selections().primary().head, Pos::new(0, 4));
    }

    #[test]
    fn esc_steps_cursor_left_mid_line() {
        // `i` at (0, 0) on "abc", then typing `x` inserts it before the
        // existing text ("xabc"), leaving the cursor on col 1. `<Esc>`
        // should step it back onto the 'x' at col 0 — not clamp-only
        // behaviour, which would leave it on col 1 ('a') since col 1 is
        // already within the line.
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();

        engine.handle_key(&mut buf, &ctx, Key::Char('i'));
        engine.handle_key(&mut buf, &ctx, Key::Char('x'));
        assert_eq!(buf.text(), "xabc");
        assert_eq!(engine.selections().primary().head, Pos::new(0, 1));

        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Escape));
        assert_eq!(engine.mode(), Mode::Normal);
        assert_eq!(engine.selections().primary().head, Pos::new(0, 0));
    }

    fn keys<B: TextBuffer>(engine: &mut VimEngine, buf: &mut B, ctx: &HostContext, keys: &str) {
        for c in keys.chars() {
            engine.handle_key(buf, ctx, Key::Char(c));
        }
    }

    fn head(engine: &VimEngine) -> Pos {
        engine.selections().primary().head
    }

    #[test]
    fn j_and_k_remember_a_display_column_across_tabs_and_wide_chars() {
        let mut buf = VecBuffer::from_text(
            "abcdefgh
	x
日本語xyz
abcdefgh",
        );
        let ctx = HostContext {
            tabstop: 4,
            ..HostContext::default()
        };
        let mut engine = VimEngine::new();
        // Display column 5: 'f'.
        keys(&mut engine, &mut buf, &ctx, "5l");
        // "	x": the tab covers columns 0-3, 'x' is column 4 — the line is
        // too short, so the cursor clamps to 'x'.
        keys(&mut engine, &mut buf, &ctx, "j");
        assert_eq!(head(&engine), Pos::new(1, 1));
        // Column 5 is the second cell of '本'.
        keys(&mut engine, &mut buf, &ctx, "j");
        assert_eq!(head(&engine), Pos::new(2, 2));
        // And the remembered column 5 is still 'f' below.
        keys(&mut engine, &mut buf, &ctx, "j");
        assert_eq!(head(&engine), Pos::new(3, 5));
        // `$` remembers "end of line" through shorter and longer lines.
        keys(&mut engine, &mut buf, &ctx, "$kk");
        assert_eq!(head(&engine), Pos::new(1, 1));
        keys(&mut engine, &mut buf, &ctx, "j");
        assert_eq!(head(&engine), Pos::new(2, 5));
    }

    /// A stateful [`HostHooks`] impl reporting a single, fixed fold —
    /// a view's own fold list, the kind of per-host state a bare `fn`
    /// pointer has no way to capture.
    #[derive(Debug)]
    struct FixedFold(Range);

    impl HostHooks for FixedFold {
        fn fold_query(&self, pos: Pos) -> Option<Range> {
            (pos.line >= self.0.start.line && pos.line <= self.0.end.line).then_some(self.0)
        }
    }

    #[test]
    fn j_and_k_skip_a_closed_fold_from_a_stateful_host() {
        let fold = Range::new(Pos::new(1, 0), Pos::new(3, 0));
        let ctx = HostContext {
            hooks: Some(std::rc::Rc::new(FixedFold(fold))),
            ..HostContext::default()
        };
        let mut buf = VecBuffer::from_text("one\ntwo\nthree\nfour\nfive");
        let mut engine = VimEngine::new();
        // `j` from the fold's header steps straight to the first line
        // past its hidden body, not into "three"/"four".
        keys(&mut engine, &mut buf, &ctx, "j");
        assert_eq!(head(&engine), Pos::new(1, 0));
        keys(&mut engine, &mut buf, &ctx, "j");
        assert_eq!(head(&engine), Pos::new(4, 0));
        // `k` back from there lands on the fold's header, same as `j`
        // only ever stopping on it rather than any line it hides.
        keys(&mut engine, &mut buf, &ctx, "k");
        assert_eq!(head(&engine), Pos::new(1, 0));
    }

    #[test]
    fn find_char_repeats_with_semicolon_and_comma() {
        let mut buf = VecBuffer::from_text("a.b.c.d");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "f.");
        assert_eq!(head(&engine), Pos::new(0, 1));
        keys(&mut engine, &mut buf, &ctx, ";");
        assert_eq!(head(&engine), Pos::new(0, 3));
        keys(&mut engine, &mut buf, &ctx, ",");
        assert_eq!(head(&engine), Pos::new(0, 1));
        keys(&mut engine, &mut buf, &ctx, "2t.");
        assert_eq!(head(&engine), Pos::new(0, 4));
        // A cancelled `f` leaves the cursor and the next key's meaning alone.
        engine.handle_key(&mut buf, &ctx, Key::Char('f'));
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Escape));
        keys(&mut engine, &mut buf, &ctx, "0");
        assert_eq!(head(&engine), Pos::new(0, 0));
    }

    #[test]
    fn gg_and_g_with_counts_and_word_motions() {
        let mut buf = VecBuffer::from_text(
            "one two
  three
four five",
        );
        let ctx = HostContext {
            startofline: true,
            ..HostContext::default()
        };
        let mut engine = VimEngine::new();
        keys(&mut engine, &mut buf, &ctx, "G");
        assert_eq!(head(&engine), Pos::new(2, 0));
        keys(&mut engine, &mut buf, &ctx, "2gg");
        assert_eq!(head(&engine), Pos::new(1, 2));
        keys(&mut engine, &mut buf, &ctx, "gg2w");
        assert_eq!(head(&engine), Pos::new(1, 2));
        keys(&mut engine, &mut buf, &ctx, "e");
        assert_eq!(head(&engine), Pos::new(1, 6));
        keys(&mut engine, &mut buf, &ctx, "ge");
        assert_eq!(head(&engine), Pos::new(0, 6));
        keys(&mut engine, &mut buf, &ctx, "}");
        assert_eq!(head(&engine), Pos::new(2, 8));
    }

    #[test]
    fn mode_display_matches_mode_changed_names() {
        assert_eq!(Mode::Normal.to_string(), "Normal");
        assert_eq!(Mode::Insert.to_string(), "Insert");
        assert_eq!(Mode::Visual(VisualKind::Char).to_string(), "Visual");
        assert_eq!(Mode::Visual(VisualKind::Line).to_string(), "VisualLine");
        assert_eq!(Mode::Visual(VisualKind::Block).to_string(), "VisualBlock");
    }

    #[test]
    fn c2w_opens_exactly_one_undo_group_across_the_whole_change() {
        // `c2w` deletes through the Insert session's own
        // `Effect::UndoGroupBegin`/`UndoGroupEnd`: the delete itself must
        // not open a second group, no matter how many keys land before
        // `<Esc>` closes it.
        let mut buf = VecBuffer::from_text("foo bar baz");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        let mut effects = engine.handle_key(&mut buf, &ctx, Key::Char('c'));
        effects.extend(engine.handle_key(&mut buf, &ctx, Key::Char('2')));
        effects.extend(engine.handle_key(&mut buf, &ctx, Key::Char('w')));
        for c in "hi".chars() {
            effects.extend(engine.handle_key(&mut buf, &ctx, Key::Char(c)));
        }
        effects.extend(engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Escape)));

        let begins = effects
            .iter()
            .filter(|e| matches!(e, Effect::UndoGroupBegin))
            .count();
        let ends = effects
            .iter()
            .filter(|e| matches!(e, Effect::UndoGroupEnd))
            .count();
        assert_eq!(
            begins, 1,
            "expected exactly one UndoGroupBegin: {effects:?}"
        );
        assert_eq!(ends, 1, "expected exactly one UndoGroupEnd: {effects:?}");
        assert_eq!(buf.text(), "hi baz");
        assert_eq!(engine.mode(), Mode::Normal);
    }

    #[test]
    fn ddu_restores_the_cursor_to_where_it_was_before_dd_not_column_0() {
        // Vim's own `u` (`:h undo-redo`): the cursor returns to wherever
        // it sat before the undone change, not the start of the deleted
        // line (`` `[ ``) — confirmed against Neovim via vimfuzz.
        let mut buf = VecBuffer::from_text("the quick brown fox jumps over the lazy dog");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.move_to(Pos::new(0, 10));
        for c in "dd".chars() {
            engine.handle_key(&mut buf, &ctx, Key::Char(c));
        }
        assert_eq!(buf.text(), "");
        engine.handle_key(&mut buf, &ctx, Key::Char('u'));
        assert_eq!(engine.primary_pos(), Pos::new(0, 10));
    }

    #[test]
    fn ddu_on_the_last_of_several_lines_restores_the_original_line_too() {
        let mut buf = VecBuffer::from_text("one\ntwo\nthree");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.move_to(Pos::new(2, 0));
        for c in "dd".chars() {
            engine.handle_key(&mut buf, &ctx, Key::Char(c));
        }
        assert_eq!(buf.text(), "one\ntwo");
        engine.handle_key(&mut buf, &ctx, Key::Char('u'));
        assert_eq!(engine.primary_pos(), Pos::new(2, 0));
    }

    #[test]
    fn u_and_ctrl_r_undo_and_redo_with_a_count() {
        let mut buf = VecBuffer::from_text("abcdef");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();

        let effects = engine.handle_key(&mut buf, &ctx, Key::Char('2'));
        assert!(effects.is_empty());
        let effects = engine.handle_key(&mut buf, &ctx, Key::Char('u'));
        assert_eq!(effects, vec![Effect::Undo { count: 2 }]);

        let effects = engine.handle_key_mod(&mut buf, &ctx, Key::Char('r'), ctrl_mods());
        assert_eq!(effects, vec![Effect::Redo { count: 1 }]);
    }

    #[test]
    fn capital_u_restores_the_line_then_toggles_back_on_a_second_press() {
        // `:h U`: three single-character deletes on one line are all one
        // streak — `U` restores the whole streak at once, and pressing it
        // again toggles right back to where the streak left the line.
        let mut buf = VecBuffer::from_text("abcdef");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();

        for _ in 0..3 {
            engine.handle_key(&mut buf, &ctx, Key::Char('x'));
        }
        assert_eq!(buf.text(), "def");

        let effects = engine.handle_key(&mut buf, &ctx, Key::Char('U'));
        assert_eq!(effects, vec![Effect::UndoGroupBegin, Effect::UndoGroupEnd]);
        assert_eq!(buf.text(), "abcdef");
        assert_eq!(engine.primary_pos(), Pos::new(0, 0));

        engine.handle_key(&mut buf, &ctx, Key::Char('U'));
        assert_eq!(buf.text(), "def");
    }

    #[test]
    fn capital_u_is_never_the_dot_repeat_candidate() {
        // `:h U`: Vim's `u_undoline` never calls `prep_redo`, so `.` after
        // `U` repeats the change made *before* `U`, not `U` itself.
        let mut buf = VecBuffer::from_text("abcdef");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();

        engine.handle_key(&mut buf, &ctx, Key::Char('x'));
        assert_eq!(buf.text(), "bcdef");

        engine.handle_key(&mut buf, &ctx, Key::Char('U'));
        assert_eq!(buf.text(), "abcdef");

        engine.handle_key(&mut buf, &ctx, Key::Char('.'));
        assert_eq!(buf.text(), "bcdef");
    }

    #[test]
    fn capital_u_swaps_its_landing_column_on_every_toggle() {
        // `:h U`: Vim's `u_undoline` swaps `b_u_line_colnr` with the
        // cursor's own column on every `U`, so the second `U` lands back
        // where the first one's cursor sat, not where tracking started.
        let mut buf = VecBuffer::from_text("abcdef");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();

        engine.move_to(Pos::new(0, 5));
        engine.handle_key(&mut buf, &ctx, Key::Char('x'));
        assert_eq!(buf.text(), "abcde");
        engine.move_to(Pos::new(0, 0));

        engine.handle_key(&mut buf, &ctx, Key::Char('U'));
        assert_eq!(buf.text(), "abcdef");
        assert_eq!(engine.primary_pos(), Pos::new(0, 5));

        engine.handle_key(&mut buf, &ctx, Key::Char('U'));
        assert_eq!(buf.text(), "abcde");
        assert_eq!(engine.primary_pos(), Pos::new(0, 0));
    }

    #[test]
    fn capital_u_with_nothing_changed_yet_fails_without_touching_the_buffer() {
        let mut buf = VecBuffer::from_text("abcdef");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();

        let effects = engine.handle_key(&mut buf, &ctx, Key::Char('U'));
        assert!(effects.is_empty());
        assert_eq!(buf.text(), "abcdef");
    }

    #[test]
    fn capital_u_only_restores_the_line_last_changed() {
        // Moving to a different line and changing it there resets which
        // line `U` targets (`:h U`'s "as soon as you move to a different
        // line U is reset").
        let mut buf = VecBuffer::from_text("one\ntwo");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();

        engine.handle_key(&mut buf, &ctx, Key::Char('x'));
        assert_eq!(buf.text(), "ne\ntwo");

        engine.move_to(Pos::new(1, 0));
        engine.handle_key(&mut buf, &ctx, Key::Char('x'));
        assert_eq!(buf.text(), "ne\nwo");

        engine.handle_key(&mut buf, &ctx, Key::Char('U'));
        assert_eq!(buf.text(), "ne\ntwo");
    }

    #[test]
    fn colon_gd_gr_and_ctrl_w_all_forward_to_the_host() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();

        for c in ":s/a/b/".chars() {
            assert!(engine.handle_key(&mut buf, &ctx, Key::Char(c)).is_empty());
        }
        let effects = engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Enter));
        assert_eq!(effects, vec![Effect::ExCommand("s/a/b/".to_string())]);

        engine.handle_key(&mut buf, &ctx, Key::Char('g'));
        let effects = engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        assert_eq!(
            effects,
            vec![Effect::HostCommand("gd".to_string(), Vec::new())]
        );

        engine.handle_key(&mut buf, &ctx, Key::Char('g'));
        let effects = engine.handle_key(&mut buf, &ctx, Key::Char('r'));
        assert_eq!(
            effects,
            vec![Effect::HostCommand("gr".to_string(), Vec::new())]
        );

        engine.handle_key_mod(&mut buf, &ctx, Key::Char('w'), ctrl_mods());
        let effects = engine.handle_key(&mut buf, &ctx, Key::Char('s'));
        assert_eq!(
            effects,
            vec![Effect::HostCommand(
                "ctrl-w".to_string(),
                vec!["s".to_string()]
            )]
        );

        engine.handle_key(&mut buf, &ctx, Key::Char('g'));
        let effects = engine.handle_key(&mut buf, &ctx, Key::Char('@'));
        assert!(effects.is_empty());
        let effects = engine.handle_key(&mut buf, &ctx, Key::Char('w'));
        assert_eq!(
            effects,
            vec![Effect::HostCommand("g@".to_string(), vec!["w".to_string()])]
        );

        assert_eq!(
            buf.text(),
            "abc",
            "every forwarded verb left the buffer alone"
        );
    }

    #[test]
    fn ampersand_and_g_ampersand_hand_their_ex_lines_to_the_host() {
        let mut buf = VecBuffer::from_text("a a\na a\na a");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();

        let effects = engine.handle_key(&mut buf, &ctx, Key::Char('&'));
        assert_eq!(effects, vec![Effect::ExCommand("s".to_string())]);

        engine.handle_key(&mut buf, &ctx, Key::Char('3'));
        let effects = engine.handle_key(&mut buf, &ctx, Key::Char('&'));
        assert_eq!(effects, vec![Effect::ExCommand(".,.+2s".to_string())]);

        engine.handle_key(&mut buf, &ctx, Key::Char('g'));
        let effects = engine.handle_key(&mut buf, &ctx, Key::Char('&'));
        assert_eq!(effects, vec![Effect::ExCommand("%s//~/&".to_string())]);
        assert!(!matches!(
            engine.last_key_outcome(),
            KeyOutcome::Unhandled(_)
        ));
        assert_eq!(buf.text(), "a a\na a\na a", "the engine never edits itself");
        assert_eq!(engine.mode(), Mode::Normal);
    }

    #[test]
    fn colon_ctrl_r_inserts_a_registers_content_into_the_command_line() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();

        for c in "\"ayy".chars() {
            engine.handle_key(&mut buf, &ctx, Key::Char(c));
        }
        assert_eq!(engine.register('a'), Some(("abc\n".to_string(), true)));

        engine.handle_key(&mut buf, &ctx, Key::Char(':'));
        engine.handle_key(&mut buf, &ctx, Key::Char('s'));
        engine.handle_key_mod(&mut buf, &ctx, Key::Char('r'), ctrl_mods());
        engine.handle_key(&mut buf, &ctx, Key::Char('a'));
        let effects = engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Enter));
        assert_eq!(effects, vec![Effect::ExCommand("sabc\n".to_string())]);
    }

    #[test]
    fn host_may_open_prompt_allows_slash_with_a_pending_operator_but_not_colon() {
        let mut buf = VecBuffer::from_text("foo bar baz");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        assert!(engine.host_may_open_prompt('/'));
        assert!(engine.host_may_open_prompt('?'));
        assert!(engine.host_may_open_prompt(':'));

        // `d` alone still composes with a search motion a host takes
        // over, but real Vim's `:` doesn't compose with a pending
        // operator at all — a host must leave that key for this engine
        // to run (and cancel the operator) instead of opening its own
        // prompt.
        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        assert!(engine.host_may_open_prompt('/'));
        assert!(engine.host_may_open_prompt('?'));
        assert!(!engine.host_may_open_prompt(':'));

        // A chord waiting on an unrelated argument (`r`'s replacement
        // character) must not be mistaken for an operator a host can
        // take `/`/`?` over.
        engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Escape));
        engine.handle_key(&mut buf, &ctx, Key::Char('r'));
        assert!(!engine.host_may_open_prompt('/'));
    }

    #[test]
    fn submit_search_with_registers_applies_a_pending_operator_a_host_kept_alive() {
        // `d/baz<CR>`, but with the host taking `/` over the instant it's
        // pressed instead of letting this engine collect the pattern
        // itself — `d` alone still reaches `handle_key` normally.
        let mut buf = VecBuffer::from_text("foo bar baz");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        let mut regs = register::EngineRegisters::default();

        assert!(engine.handle_key(&mut buf, &ctx, Key::Char('d')).is_empty());
        assert!(engine.host_may_open_prompt('/'));

        let effects =
            engine.submit_search_with_registers(&mut buf, &ctx, &mut regs, "baz", true, 1);

        assert_eq!(buf.text(), "baz");
        assert_eq!(engine.selections().primary().head, Pos::new(0, 0));
        assert!(
            effects.iter().any(|e| matches!(e, Effect::UndoGroupBegin)),
            "expected the delete's own undo group: {effects:?}"
        );
        // The deleted text landed in the register store this call was
        // given, not this engine's own default one.
        assert_eq!(
            regs.get_register('"'),
            Some(("foo bar ".to_string(), false))
        );

        // The operator is gone now that it's been applied — a stray
        // `/`/`?` right after doesn't try to run it again.
        assert!(!matches!(engine.pending, Pending::Operator(_)));
    }

    #[test]
    fn submit_search_with_registers_combines_counts_typed_around_the_operator() {
        // `2d3/x<CR>` (the operator's own count and a motion count typed
        // between it and the search, both of which reach this engine
        // normally): deletes through the 6th `/x/` match ahead of the
        // cursor, the same combined count `handle_operator_motion` itself
        // would compute for `dn`/`d/x<CR>` typed straight through.
        let text = "x ".repeat(10);
        let mut buf = VecBuffer::from_text(text.trim_end());
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        let mut regs = register::EngineRegisters::default();

        for c in "2d3".chars() {
            engine.handle_key(&mut buf, &ctx, Key::Char(c));
        }
        assert!(engine.host_may_open_prompt('/'));

        engine.submit_search_with_registers(&mut buf, &ctx, &mut regs, "x", true, 1);

        // 6 jumps past the cursor's own "x" land on the 7th one; the
        // delete runs from the start up to (but not including) that
        // match, leaving the last 4 "x"s.
        assert_eq!(buf.text(), "x x x x");
    }

    #[test]
    fn cancel_prompt_drops_the_operator_a_host_abandoned() {
        let mut buf = VecBuffer::from_text("foo bar baz");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();

        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        assert!(engine.host_may_open_prompt('/'));
        engine.cancel_prompt();

        // `d`'s operator is gone, so a plain `x` right after deletes just
        // the character under the cursor instead of running as `d`'s
        // motion.
        engine.handle_key(&mut buf, &ctx, Key::Char('x'));
        assert_eq!(buf.text(), "oo bar baz");
    }

    #[test]
    fn cancel_prompt_drops_the_operator_a_host_abandoned_then_dot_repeats_only_x() {
        // Continues `cancel_prompt_drops_the_operator_a_host_abandoned`
        // with a `.`: the abandoned `d` must not still be sitting in
        // `dot_scratch`, ready to be stitched onto `x` as an unrecognized
        // `[d, x]` that deletes nothing once replayed.
        let mut buf = VecBuffer::from_text("foo bar baz");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();

        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        assert!(engine.host_may_open_prompt('/'));
        engine.cancel_prompt();
        engine.handle_key(&mut buf, &ctx, Key::Char('x'));
        assert_eq!(buf.text(), "oo bar baz");

        engine.handle_key(&mut buf, &ctx, Key::Char('.'));
        assert_eq!(buf.text(), "o bar baz");
    }

    #[test]
    fn submit_search_with_registers_d_slash_pat_cr_is_dot_repeatable() {
        // `d/X<CR>` through a host-owned prompt must leave `.` able to
        // repeat it, exactly as if this engine had collected the pattern
        // itself a key at a time — checked by comparing against an engine
        // that actually typed it straight through.
        let ctx = HostContext::default();
        let mut regs = register::EngineRegisters::default();

        let mut host_buf = VecBuffer::from_text("aXbXcXd");
        let mut host_engine = VimEngine::new();
        assert!(host_engine
            .handle_key(&mut host_buf, &ctx, Key::Char('d'))
            .is_empty());
        assert!(host_engine.host_may_open_prompt('/'));
        host_engine.submit_search_with_registers(&mut host_buf, &ctx, &mut regs, "X", true, 1);

        let mut typed_buf = VecBuffer::from_text("aXbXcXd");
        let mut typed_engine = VimEngine::new();
        for c in "d/X".chars() {
            typed_engine.handle_key(&mut typed_buf, &ctx, Key::Char(c));
        }
        typed_engine.handle_key(&mut typed_buf, &ctx, Key::Named(NamedKey::Enter));

        assert_eq!(host_buf.text(), typed_buf.text());
        assert_eq!(
            host_engine.selections().primary().head,
            typed_engine.selections().primary().head
        );

        // `.` repeats the delete again at the new cursor — the point of
        // this test: the host-owned path must leave `last_change` set the
        // same way the typed path does.
        host_engine.handle_key(&mut host_buf, &ctx, Key::Char('.'));
        typed_engine.handle_key(&mut typed_buf, &ctx, Key::Char('.'));
        assert_eq!(host_buf.text(), typed_buf.text());
    }

    #[test]
    fn submit_search_with_registers_applies_a_pending_change_operator_and_opens_insert_session() {
        // `c/X<CR>Y<Esc>`, but with the host taking `/` over the instant
        // it's pressed — same shape as
        // `submit_search_with_registers_applies_a_pending_operator_a_host_kept_alive`,
        // but for `c`, whose motion lands the engine in Insert mode
        // instead of finishing the command outright, and must leave
        // `Self::insert_session_open` tracked the same way a `c{motion}`
        // typed straight through does (so `` `[ `` names the change's own
        // start once `<Esc>` closes it) and `.` repeatable as one change.
        let ctx = HostContext::default();
        let mut regs = register::EngineRegisters::default();

        let mut host_buf = VecBuffer::from_text("aXbXcXd");
        let mut host_engine = VimEngine::new();
        assert!(host_engine
            .handle_key(&mut host_buf, &ctx, Key::Char('c'))
            .is_empty());
        assert!(host_engine.host_may_open_prompt('/'));
        host_engine.submit_search_with_registers(&mut host_buf, &ctx, &mut regs, "X", true, 1);
        assert_eq!(host_engine.mode(), Mode::Insert);
        host_engine.handle_key(&mut host_buf, &ctx, Key::Char('Y'));
        host_engine.handle_key(&mut host_buf, &ctx, Key::Named(NamedKey::Escape));

        let mut typed_buf = VecBuffer::from_text("aXbXcXd");
        let mut typed_engine = VimEngine::new();
        for c in "c/X".chars() {
            typed_engine.handle_key(&mut typed_buf, &ctx, Key::Char(c));
        }
        typed_engine.handle_key(&mut typed_buf, &ctx, Key::Named(NamedKey::Enter));
        typed_engine.handle_key(&mut typed_buf, &ctx, Key::Char('Y'));
        typed_engine.handle_key(&mut typed_buf, &ctx, Key::Named(NamedKey::Escape));

        assert_eq!(host_buf.text(), typed_buf.text());
        assert_eq!(host_engine.marks.get('['), typed_engine.marks.get('['));

        // `.` repeats the whole `c/X<CR>Y<Esc>` as one change at the new
        // cursor.
        host_engine.handle_key(&mut host_buf, &ctx, Key::Char('w'));
        typed_engine.handle_key(&mut typed_buf, &ctx, Key::Char('w'));
        host_engine.handle_key(&mut host_buf, &ctx, Key::Char('.'));
        typed_engine.handle_key(&mut typed_buf, &ctx, Key::Char('.'));
        assert_eq!(host_buf.text(), typed_buf.text());
    }

    fn ctrl_mods() -> Modifiers {
        Modifiers::CTRL
    }

    #[test]
    fn colon_gd_and_bare_gd_produce_different_effect_variants() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();

        for c in ":gd".chars() {
            engine.handle_key(&mut buf, &ctx, Key::Char(c));
        }
        let ex_effects = engine.handle_key(&mut buf, &ctx, Key::Named(NamedKey::Enter));
        assert_eq!(ex_effects, vec![Effect::ExCommand("gd".to_string())]);

        engine.handle_key(&mut buf, &ctx, Key::Char('g'));
        let bare_effects = engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        assert_eq!(
            bare_effects,
            vec![Effect::HostCommand("gd".to_string(), Vec::new())]
        );

        assert_ne!(ex_effects, bare_effects);
    }

    #[test]
    fn d_alone_is_pending_dw_is_consumed() {
        let mut buf = VecBuffer::from_text("foo bar");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();

        engine.handle_key(&mut buf, &ctx, Key::Char('d'));
        assert_eq!(engine.last_key_outcome(), KeyOutcome::Pending);

        engine.handle_key(&mut buf, &ctx, Key::Char('w'));
        assert_eq!(engine.last_key_outcome(), KeyOutcome::Consumed);
        assert_eq!(buf.text(), "bar");
    }

    /// `zo`, `gt`, `gx` and `]c` — each a two-key chord this crate
    /// implements no completion for — report [`KeyOutcome::Unhandled`]
    /// naming both keys typed, in order, and leave the buffer untouched.
    #[test]
    fn two_key_unimplemented_chords_report_unhandled_with_the_full_sequence() {
        for (first, second) in [('z', 'g'), ('g', 't'), ('g', 'x')] {
            let mut buf = VecBuffer::from_text("abc");
            let ctx = HostContext::default();
            let mut engine = VimEngine::new();

            engine.handle_key(&mut buf, &ctx, Key::Char(first));
            assert_eq!(
                engine.last_key_outcome(),
                KeyOutcome::Pending,
                "{first}{second}: first key should still be pending"
            );
            engine.handle_key(&mut buf, &ctx, Key::Char(second));
            assert_eq!(
                engine.last_key_outcome(),
                KeyOutcome::Unhandled(vec![
                    (Key::Char(first), Modifiers::default()),
                    (Key::Char(second), Modifiers::default()),
                ]),
                "{first}{second}: expected the full 2-key sequence"
            );
            assert_eq!(buf.text(), "abc", "{first}{second} must not edit");
        }

        // `]c`: `]` has no binding of its own in this crate's grammar
        // either, same shape as `Z`/`[`.
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char(']'));
        assert_eq!(engine.last_key_outcome(), KeyOutcome::Pending);
        engine.handle_key(&mut buf, &ctx, Key::Char('c'));
        assert_eq!(
            engine.last_key_outcome(),
            KeyOutcome::Unhandled(vec![
                (Key::Char(']'), Modifiers::default()),
                (Key::Char('c'), Modifiers::default()),
            ])
        );
        assert_eq!(buf.text(), "abc");
    }

    /// `ZZ`: neither key has a binding of its own (`Z` is only ever half
    /// of `ZZ`/`ZQ` in real Vim, both unimplemented here), so the pair is
    /// reported unhandled together rather than as two single-key reports.
    #[test]
    fn zz_reports_unhandled_as_one_two_key_sequence() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();

        engine.handle_key(&mut buf, &ctx, Key::Char('Z'));
        assert_eq!(engine.last_key_outcome(), KeyOutcome::Pending);
        engine.handle_key(&mut buf, &ctx, Key::Char('Z'));
        assert_eq!(
            engine.last_key_outcome(),
            KeyOutcome::Unhandled(vec![
                (Key::Char('Z'), Modifiers::default()),
                (Key::Char('Z'), Modifiers::default()),
            ])
        );
        assert_eq!(buf.text(), "abc");
    }

    /// `K`: a single bare key with no binding at all — reported unhandled
    /// immediately, naming just itself.
    #[test]
    fn bare_k_reports_unhandled_with_a_single_key_sequence() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();

        engine.handle_key(&mut buf, &ctx, Key::Char('K'));
        assert_eq!(
            engine.last_key_outcome(),
            KeyOutcome::Unhandled(vec![(Key::Char('K'), Modifiers::default())])
        );
        assert_eq!(buf.text(), "abc");
    }

    /// `gf`'s own unrecognised-but-not-argument-shaped continuation: a
    /// key typed right after it must run as its own fresh command, not be
    /// swallowed as if it were `gf`'s argument.
    #[test]
    fn gf_is_unhandled_at_two_keys_and_does_not_swallow_the_next_one() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();

        engine.handle_key(&mut buf, &ctx, Key::Char('g'));
        engine.handle_key(&mut buf, &ctx, Key::Char('f'));
        assert_eq!(
            engine.last_key_outcome(),
            KeyOutcome::Unhandled(vec![
                (Key::Char('g'), Modifiers::default()),
                (Key::Char('f'), Modifiers::default()),
            ])
        );

        // `x` right after `gf` deletes forward as its own fresh command,
        // rather than being swallowed as `gf`'s own argument.
        engine.handle_key(&mut buf, &ctx, Key::Char('x'));
        assert_eq!(engine.last_key_outcome(), KeyOutcome::Consumed);
        assert_eq!(buf.text(), "bc");
    }

    /// `Ctrl-S` in Normal mode — this crate's own analogue of the issue's
    /// `<C-s>` row: no binding, so no character is deleted and Insert mode
    /// is never entered, and it's reported `Unhandled` (not a silent
    /// `Consumed` no-op) so a host can run its own leader/Lua binding for
    /// it.
    #[test]
    fn ctrl_s_in_normal_mode_is_a_no_op() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        let effects = engine.handle_key_mod(&mut buf, &ctx, Key::Char('s'), ctrl_mods());
        assert!(effects.is_empty());
        assert_eq!(buf.text(), "abc");
        assert_eq!(engine.mode(), Mode::Normal);
        assert_eq!(
            engine.last_key_outcome(),
            KeyOutcome::Unhandled(vec![(Key::Char('s'), ctrl_mods())])
        );
    }

    /// An unbound `Alt`/`Cmd` chord reports `Unhandled` the same way an
    /// unbound `Ctrl` chord does.
    #[test]
    fn unbound_alt_and_cmd_chords_report_unhandled() {
        for mods in [Modifiers::ALT, Modifiers::CMD] {
            let mut buf = VecBuffer::from_text("abc");
            let ctx = HostContext::default();
            let mut engine = VimEngine::new();
            engine.handle_key_mod(&mut buf, &ctx, Key::Char('x'), mods);
            assert_eq!(
                engine.last_key_outcome(),
                KeyOutcome::Unhandled(vec![(Key::Char('x'), mods)]),
                "{mods:?}+x should report Unhandled"
            );
        }
    }

    /// A count prefix on its own is still waiting on the command it
    /// counts — `3` alone reports `Pending`, not `Consumed`, per
    /// [`KeyOutcome::Pending`]'s own contract.
    #[test]
    fn a_bare_count_prefix_reports_pending() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();
        engine.handle_key(&mut buf, &ctx, Key::Char('3'));
        assert_eq!(engine.last_key_outcome(), KeyOutcome::Pending);
    }

    /// `3gt`: the count typed ahead of an unimplemented `g`-chord is kept
    /// in the reported sequence, not dropped once `g` takes it — a host
    /// running its own `gt` binding needs the count (`go to tab 3`).
    #[test]
    fn count_prefixed_unbound_chord_keeps_the_count_in_the_report() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();

        engine.handle_key(&mut buf, &ctx, Key::Char('3'));
        assert_eq!(engine.last_key_outcome(), KeyOutcome::Pending);
        engine.handle_key(&mut buf, &ctx, Key::Char('g'));
        assert_eq!(engine.last_key_outcome(), KeyOutcome::Pending);
        engine.handle_key(&mut buf, &ctx, Key::Char('t'));
        assert_eq!(
            engine.last_key_outcome(),
            KeyOutcome::Unhandled(vec![
                (Key::Char('3'), Modifiers::default()),
                (Key::Char('g'), Modifiers::default()),
                (Key::Char('t'), Modifiers::default()),
            ])
        );
        assert_eq!(buf.text(), "abc");
    }

    /// `"aK`: a named-register prefix ahead of an unbound bare key is also
    /// kept in the reported sequence, the same as a count prefix.
    #[test]
    fn register_prefixed_unbound_key_keeps_the_register_in_the_report() {
        let mut buf = VecBuffer::from_text("abc");
        let ctx = HostContext::default();
        let mut engine = VimEngine::new();

        engine.handle_key(&mut buf, &ctx, Key::Char('"'));
        assert_eq!(engine.last_key_outcome(), KeyOutcome::Pending);
        engine.handle_key(&mut buf, &ctx, Key::Char('a'));
        assert_eq!(engine.last_key_outcome(), KeyOutcome::Pending);
        engine.handle_key(&mut buf, &ctx, Key::Char('K'));
        assert_eq!(
            engine.last_key_outcome(),
            KeyOutcome::Unhandled(vec![
                (Key::Char('"'), Modifiers::default()),
                (Key::Char('a'), Modifiers::default()),
                (Key::Char('K'), Modifiers::default()),
            ])
        );
        assert_eq!(buf.text(), "abc");
    }

    /// Every `Ctrl`/`Alt`/`Cmd` + printable key in Normal mode either has a
    /// binding already exercised by this module's other tests, or leaves
    /// text, mode and registers untouched — the table-driven corpus this
    /// issue's acceptance calls for. `Ctrl` is checked against this crate's
    /// own bound set; `Alt`/`Cmd` have no Normal-mode bindings at all, so
    /// every one of them must be a no-op.
    #[test]
    fn unbound_modifier_chords_in_normal_mode_never_edit_or_change_mode() {
        const CTRL_BOUND: &[char] = &[
            'a', 'x', 'o', 'i', 'r', 'd', 'u', 'f', 'b', 'e', 'y', 'w', 'v',
        ];
        let printable: Vec<char> = ('a'..='z').chain('A'..='Z').chain('0'..='9').collect();

        for &mods in &[Modifiers::CTRL, Modifiers::ALT, Modifiers::CMD] {
            for &c in &printable {
                if mods.ctrl && CTRL_BOUND.contains(&c) {
                    continue;
                }
                let mut buf = VecBuffer::from_text("abc");
                let ctx = HostContext::default();
                let mut engine = VimEngine::new();
                engine.handle_key_mod(&mut buf, &ctx, Key::Char(c), mods);
                assert_eq!(
                    buf.text(),
                    "abc",
                    "{mods:?}+{c:?} edited the buffer in Normal mode"
                );
                assert_eq!(
                    engine.mode(),
                    Mode::Normal,
                    "{mods:?}+{c:?} changed Normal mode"
                );
            }
        }
    }
}
