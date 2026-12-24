//! Conformance runner over the vendored, Neovim-derived corpus in
//! `tests/corpus/*.toml` — see `tests/corpus/README.md` for where it comes
//! from and its fixture shape.
//!
//! `VimEngine`'s grammar is a small, documented subset of Vim
//! (`quadraui-vim/src/engine.rs`'s module doc), so most corpus **areas**
//! can't pass yet; [`EXPECTED_UNSUPPORTED_AREAS`] skips them wholesale,
//! by name, rather than silently. [`SMOKE_SUBSET`] carves a handful of
//! individually-verified cases back out of an unsupported area to prove
//! the fixture → engine → comparison pipeline end to end even while every
//! area is still listed. [`KNOWN_DEVIATIONS`] is the gate for cases that
//! *are* run (because their area isn't on the unsupported list, or they're
//! in the smoke subset) but don't yet match Neovim: both lists are
//! bidirectional — an entry that stops matching reality (a case that now
//! passes despite being listed, or a listed label that no longer exists or
//! was never run) fails the test, so the lists can only shrink honestly.

use std::collections::HashSet;
use std::fmt::Write as _;

use quadraui_text::{
    Effect, Key, Modifiers, NamedKey, Pos, Selection, Selections, TextBuffer, VecBuffer,
};
use quadraui_vim::{HostContext, Mode, VimEngine, VisualKind};
use serde::Deserialize;

// ---------------------------------------------------------------------
// Fixture shape (mirrors tests/corpus/README.md).
// ---------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct CorpusFile {
    #[serde(default, rename = "case")]
    cases: Vec<Fixture>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    label: String,
    lines: Vec<String>,
    keys: String,
    #[serde(default)]
    setup: String,
    #[serde(default)]
    selections: Vec<SelectionSpec>,
    expect: Expect,
}

#[derive(Debug, Deserialize)]
struct SelectionSpec {
    anchor: PosSpec,
    head: PosSpec,
}

#[derive(Debug, Deserialize, Clone, Copy)]
struct PosSpec {
    line: usize,
    col: usize,
}

impl From<PosSpec> for Pos {
    fn from(spec: PosSpec) -> Self {
        Pos::new(spec.line, spec.col)
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Expect {
    lines: Vec<String>,
    #[serde(default)]
    selections: Vec<SelectionSpec>,
    mode: String,
    /// Asserted only when present — no vendored fixture actually names
    /// `regs`, so this is never run against the register store this crate
    /// does implement.
    #[serde(default)]
    regs: Option<toml::Value>,
    /// Reserved; `tests/vim_corpus.rs` on the vimcode side parses this but
    /// asserts nothing concrete about it either. Deserialised (so a
    /// fixture that sets it still parses) but never read — not `dead_code`
    /// in the usual sense, so it's named explicitly rather than silenced.
    #[serde(default)]
    #[allow(dead_code)]
    effects: Option<toml::Value>,
}

// ---------------------------------------------------------------------
// The vendored corpus itself.
// ---------------------------------------------------------------------

/// One `(area, vendored TOML)` pair per `tests/corpus/*.toml` file.
const AREAS: &[(&str, &str)] = &[
    ("abbrev", include_str!("corpus/abbrev.toml")),
    ("bool_opt", include_str!("corpus/bool_opt.toml")),
    ("dot", include_str!("corpus/dot.toml")),
    ("ex", include_str!("corpus/ex.toml")),
    ("fold", include_str!("corpus/fold.toml")),
    ("ins", include_str!("corpus/ins.toml")),
    ("mac", include_str!("corpus/mac.toml")),
    ("map", include_str!("corpus/map.toml")),
    ("mark", include_str!("corpus/mark.toml")),
    ("misc", include_str!("corpus/misc.toml")),
    ("num", include_str!("corpus/num.toml")),
    ("nvim", include_str!("corpus/nvim.toml")),
    ("op", include_str!("corpus/op.toml")),
    ("opt", include_str!("corpus/opt.toml")),
    ("reg", include_str!("corpus/reg.toml")),
    ("scroll", include_str!("corpus/scroll.toml")),
    ("search", include_str!("corpus/search.toml")),
    ("to", include_str!("corpus/to.toml")),
    ("undo", include_str!("corpus/undo.toml")),
    ("vb", include_str!("corpus/vb.toml")),
    ("vis", include_str!("corpus/vis.toml")),
    ("word", include_str!("corpus/word.toml")),
];

/// Areas not yet implemented at all by `VimEngine`'s current grammar
/// (Normal-mode cursor motions, `i`, `<Esc>`, `x`, counts) — skipped
/// wholesale rather than silently. An area leaves this list once enough of
/// its grammar exists for the fixtures to run; [`KNOWN_DEVIATIONS`] then
/// covers whatever still deviates.
const EXPECTED_UNSUPPORTED_AREAS: &[&str] =
    &["abbrev", "bool_opt", "ex", "fold", "map", "misc", "opt"];

/// Individual cases run (and must pass) despite their area being on
/// [`EXPECTED_UNSUPPORTED_AREAS`] — verified by hand against this crate's
/// current grammar, proving the fixture → engine → comparison pipeline
/// end to end before any whole area is implemented.
const SMOKE_SUBSET: &[(&str, &str)] = &[
    ("misc", "misc:deep count 100x"),
    ("misc", "misc:Esc in normal no-op"),
    ("misc", "misc:insert Esc with count 0"),
    // Motion-only MISC cases.
    ("misc", "misc:count 0 not a count"),
    ("misc", "misc:10 then 0"),
    ("misc", "misc:20|"),
    ("misc", "misc:count on ) motion"),
    (
        "misc",
        "misc:mb:dollar reports column after multi-byte-final line",
    ),
    ("misc", "misc:Q skip"),
    ("misc", "misc:ZZ skip"),
    ("misc", "misc:tilde op setting? tildeop skip"),
    ("misc", "misc:~ count past eol cursor"),
    ("misc", "misc:J with 2 count"),
    ("misc", "misc:g~3~"),
    ("misc", "misc:g~g~"),
    ("misc", "misc:count 2 on ~"),
    ("misc", "misc:cc on last line indent"),
    ("misc", "misc:5>>"),
    ("misc", "misc:3 then Esc then x"),
    ("misc", "misc:g then Esc"),
    ("misc", "misc:f then Esc"),
    ("op", "op:x on tab"),
    ("op", "op:mb:x on emoji"),
    ("opt", "opt:whichwrap h wraps to end of previous line"),
    ("opt", "opt:whichwrap l wraps to start of next line"),
];

/// Cases that run (area not on [`EXPECTED_UNSUPPORTED_AREAS`], or listed in
/// [`SMOKE_SUBSET`]) but don't currently match Neovim's recorded `expect`.
/// Bidirectional: a label here that starts passing must be deleted, same as
/// vimcode's own per-driver gate (`tests/corpus/README.md`).
const KNOWN_DEVIATIONS: &[(&str, &str)] = &[
    // Section, method, comment and `#if` motions (`]]`, `[(`, `]m`, `]*`, `]#`, …).
    ("word", "word:]]"),
    ("word", "word:[["),
    ("word", "word:[("),
    ("word", "word:])"),
    ("word", "word:]["),
    ("word", "word:[]"),
    ("word", "word:]m next method start"),
    ("word", "word:[m previous method start"),
    ("word", "word:]M next method end"),
    ("word", "word:]* comment end"),
    ("word", "word:[* comment start"),
    ("word", "word:]/ comment end"),
    ("word", "word:[/ comment start"),
    ("word", "word:]# forward to matching #else/#endif"),
    ("word", "word:[# backward to matching #if/#else"),
    // Screen-line motions (`g0`, `g^`, `g$`, `gm`), which need the host's
    // window width; `gM` and `go`.
    ("word", "word:g0"),
    ("word", "word:g<Home> start of screen line"),
    ("word", "word:g^ first non-blank of screen line"),
    ("word", "word:g$ end of screen line"),
    ("word", "word:g<End> end of screen line"),
    ("word", "word:gm"),
    ("word", "word:gM"),
    ("word", "word:go"),
    // `>>`, `:`-commands and `'virtualedit'` — not this issue's `d`/`y`.
    ("word", "word:virtualedit=all lets l pass $"),
    // `<BS>`/`<Tab>` rounding to a `'shiftwidth'`/`'softtabstop'` stop
    // within the indent (`'smarttab'`) — this crate's `<BS>`/`<Tab>`
    // always move/insert one character at a time.
    ("ins", "ins:BS over indent (nvim smarttab)"),
    ("ins", "ins:BS mid indent"),
    ("ins", "ins:Tab uses softtabstop not tabstop"),
    ("ins", "ins:BS over softtabstop removes a whole soft-tab"),
    // Backspacing over a line's pre-existing leading whitespace (not an
    // autoindent this session itself inserted) joins with the previous
    // line one character early, rather than deleting that whitespace as
    // one `'backspace'`-"indent" unit first.
    ("ins", "ins:BS join with autoindent"),
    // A `:`-command embedded in `keys` (`:set ts=8<CR>`, `:set noet<CR>`,
    // `:s/a/b/<CR>`) — this crate has no command-line mode yet.
    ("ins", "ins:Tab at start (nosmarttab)"),
    ("ins", "ins:Tab mid line ts8"),
    ("ins", "ins:C-t noet"),
    ("ins", "ins:C-o :s"),
    // `Ctrl-E`/`Ctrl-Y` (copy the character below/above the cursor) aren't
    // part of this issue's Insert-key list and aren't implemented.
    ("ins", "ins:C-e"),
    ("ins", "ins:C-y"),
    // Completion (`Ctrl-N`/`Ctrl-P`/`Ctrl-X{sub}`) is forwarded to the host
    // as `Effect::HostCommand` and never touches the buffer itself — these
    // fixtures expect Neovim's own completion engine to have inserted text.
    ("ins", "ins:C-n completion"),
    ("ins", "ins:C-p completion"),
    ("ins", "ins:C-x C-l line completion"),
    ("ins", "ins:C-x C-f filename completion"),
    // `Ctrl-R{reg}` in Insert mode reads `HostContext::register_lookup`, a
    // host-supplied callback — never this crate's own register store, so a
    // register an operator filled earlier in the same fixture is invisible
    // to it.
    ("ins", "ins:C-r register linewise mid line"),
    ("ins", "ins:C-r with tab in register"),
    // Word-wise/shifted arrows (`<C-Left>`/`<C-Right>`/`<S-Left>`/`<S-Right>`)
    // aren't in this crate's key notation at all — `parse_keys` has no
    // `<C-Left>`/`<C-Right>`/`<S-Left>`/`<S-Right>` spelling, so these never
    // even reach the engine.
    ("ins", "ins:C-Left word back"),
    ("ins", "ins:C-Right word fwd"),
    ("ins", "ins:C-Right last word"),
    ("ins", "ins:S-Left word back"),
    ("ins", "ins:S-Right word fwd"),
    ("ins", "ins:C-Left wraps line"),
    ("ins", "ins:C-Left then dot"),
    ("ins", "ins:C-Left in macro"),
    // ---------------------------------------------------------------
    // `op`/`reg`: everything beyond this issue's `d`/`y`/`c`/text-object
    // (+ `x`/`X`/`D`/`Y`) and `p`/`P`/`gp`/`gP` — Ctrl-A/Ctrl-X, the
    // ex/search/mark motions as operator targets, `v`/`V`/`Ctrl-V` forcing a
    // pending operator's motion type, and the expression/command/search
    // registers. Each is its own later issue (#3493 `Ctrl-A`/`Ctrl-X`);
    // none is `d`/`y`/`c`/`p`/`P` or a text object itself.
    // ---------------------------------------------------------------

    // Mark motions (`` ` ``, `'`) as an operator's target — a different
    // motion family from the search motions (`/`, `?`, `n`, `N`) this
    // crate's operator-pending grammar now also composes with.
    ("op", "op:d'a"),
    ("op", "op:d`a"),
    // `;`/`,` repeating the last `f`/`F`/`t`/`T` as an operator's own motion
    // (rather than as a plain cursor move) — not part of this issue's
    // `f`/`F`/`t`/`T` operator support.
    ("op", "op:d;"),
    ("op", "op:d,"),
    // Visual mode (`v`/`V`/`Ctrl-V`) — including forcing a pending
    // operator's motion type onto a different kind (`:h o_v`) and a
    // blockwise register's own put — not part of this issue.
    ("op", "op:dvj charwise force"),
    ("op", "op:dVw linewise force"),
    ("op", "op:dVj linewise force"),
    ("op", "op:dve exclusive force"),
    ("op", "op:dv$"),
    ("op", "op:d<C-v>j blockwise force"),
    // `]p`/`[p` (indent-adjusted put) — a different feature from plain
    // `p`/`P`.
    ("op", "op:]p"),
    ("op", "op:[p"),
    // These fixtures drive `:set <option>=<value><CR>` to change
    // 'tabstop'/'expandtab'/'shiftwidth'/'shiftround' at runtime before
    // shifting; `:`-commands are swallowed verbatim (not parsed) until
    // EX-command support lands, so the option never actually changes and
    // the shift runs against the HostContext the fixture's `setup` field
    // set instead.
    ("op", "op:>> noet ts4"),
    ("op", "op:>>>> noet ts4"),
    ("op", "op:>> existing tab noet"),
    ("op", "op:>> shiftround rounds up"),
    ("op", "op:<< shiftround rounds down"),
    // `=` has no real indenter (it emits `Effect::HostCommand` for the
    // host to carry out), so it never reformats the buffer itself — a
    // permanent deviation, not a bug.
    ("op", "op:=G braces"),
    ("op", "op:=ip flat"),
    ("op", "op:== single"),
    // `gq`/`gw` (format) — not `d`/`y`/`p`.
    ("op", "op:gqq tw20"),
    ("op", "op:gqip tw20"),
    ("op", "op:gqj joins short"),
    ("op", "op:gwip cursor"),
    ("op", "op:gqq cursor"),
    ("op", "op:gqq indented"),
    ("op", "op:Vgq"),
    // `!` (filter through an external command) — needs a host process, not
    // part of this crate's buffer-only seam.
    ("op", "op:!Gsort"),
    ("op", "op:!!tr"),
    // `O`/`o`/`A` with `'autoindent'`/`'expandtab'`/`'tabstop'` interacting
    // with Insert mode's own indent handling — unrelated to this issue's
    // operators.
    ("op", "op:2O"),
    ("op", "op:A Tab noet"),
    // `r` replacing a combining-mark cluster: like `x` below, `r` replaces
    // one codepoint at the cursor, not one grapheme cluster — a real gap in
    // `r` itself, not a missing operator.
    (
        "op",
        "op:mb:rX replaces combining-mark cluster with one char",
    ),
    // `x` is this issue's own operator, but it deletes one codepoint at the
    // cursor, not one grapheme cluster or one screen cell: a combining
    // mark, a decomposed Hangul jamo sequence, or `2x` on a double-width
    // cell all leave text behind that Vim's `x` would have taken with
    // them. Grapheme-cluster-aware deletion is a real gap in `x` itself,
    // tracked here rather than deferred to another issue.
    ("op", "op:mb:x deletes combining-mark cluster"),
    ("op", "op:mb:x deletes decomposed hangul jamo cluster"),
    ("op", "op:mb:2x counts cells not codepoints"),
    // `":`/`"/` (last command-line / last search pattern) — the special
    // registers holding each, not this crate's engine-side
    // `last_search_pattern` state `n`/`N` read; this crate has no command
    // line at all, and no register reads `"/` yet either.
    ("reg", "reg:\": last cmd"),
    ("reg", "reg:\"/ last search"),
    // `Ctrl-R{reg}` in Insert mode — see the `ins:C-r ...` entries above;
    // same host-callback seam, not this crate's register store.
    ("reg", "reg:i C-r a"),
    ("reg", "reg:i C-r \""),
    ("reg", "reg:i C-r 0"),
    ("reg", "reg:i C-r a linewise"),
    // `"ayy "ap` (a count on a visual-block-style named-register paste) —
    // not part of this issue.
    ("reg", "reg:\"ayy \"ap count in visual"),
    // `:normal` — this crate has no command line.
    ("reg", "reg:\"a in :normal"),
    // The expression register `"=` — needs an expression evaluator this
    // crate doesn't have.
    ("reg", "reg:\"= expr"),
    ("reg", "reg:C-r = in insert"),
    // ---------------------------------------------------------------
    // `to`: operator + text-object composition (this issue's own area).
    // Every failure here falls into a gap this crate already deviates on
    // elsewhere in the corpus, not a new one.
    // ---------------------------------------------------------------

    // `=ip` — `=` has no real indenter (`:h v_ib`'s formatter), same
    // permanent deviation as `op:=ip flat` above.
    ("to", "to:=ip"),
    // ---------------------------------------------------------------
    // `num`: `Ctrl-A`/`Ctrl-X` (this issue's own area). Every failure here
    // falls into a gap this crate already deviates on elsewhere in the
    // corpus, not a new one.
    // ---------------------------------------------------------------
    // ---------------------------------------------------------------
    // `mac`: macros (`q`/`@`/`@@`, this issue's own area).
    // ---------------------------------------------------------------

    // A macro containing `:s/a/b/<CR>` — this crate forwards `:`-command
    // text verbatim as `Effect::HostCommand` rather than running an ex
    // layer (`:h :s`), same gap as `undo:u after :%s cursor`; nothing
    // substitutes either live or replayed from a macro.
    ("mac", "mac:macro with :s"),
    // ---------------------------------------------------------------
    // ---------------------------------------------------------------
    // `mark`: marks, the jump list and the change list (this issue's own
    // area). Every failure here falls into a gap this crate already
    // deviates on elsewhere in the corpus, not a new one.
    // ---------------------------------------------------------------

    // `` `] `` after a yank — a yank never calls `TextBuffer::apply` (it
    // only reads the buffer into a register), so there's no `Edit` for
    // `marks::TrackedBuffer` to see; `` `[ ``/`` `] `` only update from an
    // edit-producing command (a put, an operator, …) here.
    ("mark", "mark:`] after yank"),
    // `d'a`/`` c`a `` — marks aren't an operator's motion target yet, same
    // gap as `op:d'a`/`` op:d`a `` already on the `op` list. `y'a`/
    // `` y`a `` aren't listed: an operator-pending `` ` ``/`'` with no
    // mark-motion support cancels the whole `{op}{mark-char}{name}` chord
    // rather than leaving `{name}` to run as a fresh command, and for a
    // yank — which never edits — that cancellation is indistinguishable
    // from a real mark-motion yank whenever the cursor doesn't move,
    // which both `mark:y'a cursor`'s and `` op:y`a cursor ``'s starting
    // position satisfies.
    ("mark", "mark:d'a linewise"),
    ("mark", "mark:c`a"),
    // `:s` — this crate has no command line yet, same gap as every
    // `ins:C-o :s`-style fixture already on the `ins` list.
    ("mark", "mark:`[ `] after :s"),
    // ---------------------------------------------------------------
    // `search`: `/`, `?`, `n`, `N`, `*`, `#`, `g*`, `g#` and search offsets
    // (this issue's own area). Every failure here falls into a gap this
    // crate already deviates on elsewhere in the corpus, not a new one.
    // ---------------------------------------------------------------

    // A `:set`/`:s` embedded in `keys` (`:set ic<CR>`, `:set ic scs<CR>`) —
    // this crate has no command line yet, same gap as every
    // `ins:C-o :s`-style fixture already on the `ins` list; the option
    // never actually changes, so the search runs against whatever
    // `HostContext` the fixture's `setup` field set instead. Only the
    // cases where that actually changes the outcome are listed — a
    // fixture whose expectation happens to hold either way (a literal
    // `\C`/`\c` pattern override, or a pattern with only one case-variant
    // in the buffer) passes regardless and isn't a deviation.
    ("search", "search:ic"),
    ("search", "search:scs lower"),
    ("search", "search:* with ic scs"),
    // `* then :s//` / `/ then :s//` — `:s` itself, same gap as above.
    ("search", "search:* then :s//"),
    ("search", "search:/ then :s//"),
    // `gn`/`gN` (select the next/previous search match as a Visual
    // selection or an operator's own text object, `:h gn`) and `gd` (jump
    // to the identifier's local declaration, `:h gd`) — different
    // primitives from the plain `/`/`?`/`n`/`N`/`*`/`#`/`g*`/`g#` motions
    // and operator-composed search this issue covers; `gn`/`gN` also need
    // Visual mode for their selecting half, same gap as the
    // `op:p charwise multiline`/`op:dvj charwise force`/… group.
    ("search", "search:gd"),
    ("search", "search:gn selects"),
    ("search", "search:cgn ."),
    ("search", "search:dgn"),
    ("search", "search:gN"),
    ("search", "search:gn wraps when wrapscan on"),
    // ---------------------------------------------------------------
    // `scroll`: scroll and screen motions (this issue's own area). Every
    // failure here falls into a gap this crate already deviates on
    // elsewhere in the corpus, or needs a feature outside this issue's
    // `Ctrl-D`/`Ctrl-U`/`Ctrl-F`/`Ctrl-B`/`Ctrl-E`/`Ctrl-Y`/`H`/`M`/`L`/
    // `zt`/`zz`/`zb` list.
    // ---------------------------------------------------------------

    // `dM` — `M` as an operator's own motion needs `operator.rs`'s `Op`/
    // `apply_linewise` to know about it, unlike `dH`/`dL`, which do.
    ("scroll", "scroll:dM"),
    // `'scrolloff'` — not a `HostContext` option this issue adds, and
    // `:set so=5` never runs anyway (no ex layer; see every `:`-embedded
    // `ins:C-o :s`-style fixture above).
    ("scroll", "scroll:so=5 30G H"),
    ("scroll", "scroll:so=5 C-e"),
    // `zl`/`zh`/`zL`/`zH`/`ze`/`zs` — Vim's *horizontal* scroll, a
    // different axis (`'sidescroll'`/screen columns) from the vertical
    // `zt`/`zz`/`zb` this issue lists; `crate::scroll` has no column-
    // viewport concept at all yet.
    (
        "scroll",
        "scroll:zl scrolls view right and pulls the cursor into it",
    ),
    (
        "scroll",
        "scroll:zh scrolls view left and pulls the cursor into it",
    ),
    ("scroll", "scroll:zL scrolls a half screenwidth right"),
    ("scroll", "scroll:zH scrolls a half screenwidth left"),
    ("scroll", "scroll:ze scrolls so cursor is at the right edge"),
    ("scroll", "scroll:zs scrolls so cursor is at the left edge"),
    // ---------------------------------------------------------------
    // `undo`: `u`/`Ctrl-R`/`U` with counts (this issue's own area). Every
    // failure here either depends on a feature this crate doesn't have at
    // all (macros, dot-repeat, Visual mode, an ex layer) or sits past
    // what `` `[ ``/`` `] `` plus a host's own undo storage can restore.
    // ---------------------------------------------------------------

    // `U` is this crate's simplified stand-in for Vim's real per-line
    // undo/redo-toggle (`:h U`), which needs its own line-snapshot
    // storage this issue doesn't add — same simplification vimcode's own
    // Neovim-conformance harness settled on, and its
    // `tests/nvim_conformance.rs` records the `[""]`/`["def"]` these two
    // fixtures expect as an exporter artifact of `nvim_buf_set_lines`'s
    // undofile interaction: typing `xxxU` on `"abcdef"` through a real,
    // interactive `nvim --headless` gives back `"abcdef"`, matching
    // `:h U`'s documented behavior, not what got recorded here.
    ("undo", "undo:U"),
    ("undo", "undo:UU"),
    // `Ctrl-G u` (start a new undo-able change without leaving Insert
    // mode) and a cursor key breaking the current Insert session's undo
    // in two — neither is a key this crate's Insert-mode grammar binds.
    ("undo", "undo:C-g u splits"),
    ("undo", "undo:arrow breaks undo"),
    // `:%s` actually substituting — this crate forwards `:`-command text
    // verbatim as `Effect::HostCommand` rather than running an ex layer
    // (`:h :s`), so nothing happens for `u` to undo.
    ("undo", "undo:u after :%s cursor"),
    // `g-`/`g+` (undo-tree time travel) are a different pair of commands
    // from `u`/`Ctrl-R`/`U` this issue lists, and need the branching
    // undo tree `quadraui_editor::document::undo` doesn't build yet — a
    // linear `UndoStack` has no abandoned branch for them to cross.
    ("undo", "undo:g- crosses a branch abandoned by u then edit"),
    ("undo", "undo:g+ crosses a branch abandoned by u then edit"),
    // ---------------------------------------------------------------
    // `vis`: charwise/linewise Visual (this issue's own area). Every
    // failure here falls into a gap this crate already deviates on
    // elsewhere in the corpus, not a new one.
    // ---------------------------------------------------------------

    // `:normal` and a bare `:`-range-then-command — this crate has no
    // command line, same gap as every `ins:C-o :s`-style fixture above.
    ("vis", "vis:Vj:normal"),
    ("vis", "vis:vj: shows range then s"),
    // `=` has no real indenter (`:h v_ib`'s formatter), same permanent
    // deviation as `op:=ip flat` above.
    ("vis", "vis:Vj="),
    // `gq` (format) — not `d`/`y`/`c`/a text object, same gap as
    // `op:gqq tw20`/… above.
    ("vis", "vis:vjgq"),
    // ---------------------------------------------------------------
    // `dot`: `.` for every operator/motion/text-object/Insert command,
    // with counts (this issue's own area). Every failure here falls into
    // a gap this crate already deviates on elsewhere in the corpus, not a
    // new one.
    // ---------------------------------------------------------------

    // `:s`/`&`/`g&`/`@:` — this crate has no ex-command grammar (`:s`
    // never actually substitutes, so there's nothing for `&`/`g&` to
    // repeat and nothing for `@:` to re-run), same gap as every
    // `ins:C-o :s`-style fixture above.
    ("dot", "dot:& repeat sub"),
    ("dot", "dot:g&"),
    ("dot", "dot:@:"),
    // `:h redo-register`: repeating a numbered-register paste (`"1p . .`)
    // advances to the next register (1, then 2, then 3, …) each time `.`
    // runs — a register-store behaviour `crate::repeat` doesn't special-
    // case, so a bare `.` here just re-pastes register 1 every time.
    ("dot", "dot:\"1p . . increments"),
    // `i<C-w>X<Esc>j$.` from an initial column one past the last
    // character of a 5-character line — out of bounds for a Normal-mode
    // cursor (real Vim's Normal-mode column never exceeds the last
    // character's), so Neovim's own cursor was already clamped one
    // column left of what this fixture's initial selection records by
    // the time it actually ran `i`, landing `<C-w>` one word-character
    // short of where this crate's literal, unclamped `VimEngine::from_state`
    // puts it.
    ("dot", "dot:i<C-w> ."),
    // Cursor-repositioning keys mid-insert (`<Left>`/`<Right>`/`<Home>`/
    // `<End>`/`<Up>`, and `<BS>` deleting past the point the insert session
    // started) are recorded into the dot-repeat span the same as any other
    // keystroke, so `.` replays them literally against the new cursor
    // position. Real Vim's own `.` instead replays only the net inserted
    // text at the point the repeated command entered Insert, so a session
    // that moves the cursor before leaving Insert mode diverges on where
    // and what each crate repeats.
    ("dot", "dot:A X Left Y j ."),
    ("dot", "dot:A X Left Esc keeps insert"),
    ("dot", "dot:3ix Left y j ."),
    ("dot", "dot:cw X Left Y ."),
    ("dot", "dot:o x Left y j ."),
    ("dot", "dot:two Lefts keep last segment"),
    ("dot", "dot:A X Home Y j ."),
    ("dot", "dot:i X End Y j ."),
    ("dot", "dot:A X Up Y jj ."),
    ("dot", "dot:Left then BS BS j ."),
    // ---------------------------------------------------------------
    // `nvim`: single-buffer "keys -> buffer + cursor" rows mined from
    // Neovim's own test suite, hand-authored rather than exported — see
    // `tests/corpus/README.md`.
    // ---------------------------------------------------------------

    // `dd`/`cc` with a count that reaches or passes the last line: real Vim
    // clamps the count to however many lines remain and still performs
    // the delete, or aborts entirely once the starting line is already
    // the last one; this crate's `dd`/`cc` always deletes exactly the
    // requested count of lines, even past the buffer's end.
    ("nvim", "nvim:dd_last_line"),
    ("nvim", "nvim:cc_count_beyond_buffer_clamps_not_aborts"),
    ("nvim", "nvim:5dd_from_last_line_aborts"),
    ("nvim", "nvim:2dd_on_last_line_aborts"),
    // `j` on the last line is a no-op in real Vim (there's no line below to
    // move to); this crate's `j` still looks for one and lands on a
    // boundary clamp of its own.
    ("nvim", "nvim:j_on_last_line"),
    // `:put`/`:k`/`:mark` with an explicit `{address}` — this crate has no
    // ex-command grammar at all, same gap as every `:`-command fixture
    // elsewhere in the corpus.
    ("nvim", "nvim:ex_put_bang_before_current_line"),
    ("nvim", "nvim:ex_put_with_line_address"),
    ("nvim", "nvim:ex_put_address_zero"),
    ("nvim", "nvim:ex_k_with_line_address"),
    ("nvim", "nvim:ex_mark_with_line_address"),
    // `da\`` (delete around backtick-delimited text object) — this crate's
    // text objects don't include backtick-quoted spans.
    ("nvim", "nvim:da_backtick"),
    // `dG` on the last line, with a trailing blank line already present —
    // this crate's `dG` doesn't preserve that trailing newline the way
    // Neovim's does.
    ("nvim", "nvim:dG_delete_to_end"),
];

// ---------------------------------------------------------------------
// Key notation (`tests/corpus/README.md`'s grammar: literal chars, `<Esc>`,
// `<CR>`/`<Enter>`, `<BS>`, `<Tab>`, `<Del>`/`<Delete>`, the four arrows,
// `<Home>`/`<End>`, `<C-x>` Ctrl-chords).
// ---------------------------------------------------------------------

/// Parses a fixture's `keys` string into a sequence of
/// `quadraui_text::Key`s paired with whichever `Modifiers` go with them, or
/// `None` if it names something this runner can't spell at all (today, the
/// word-wise/shifted arrows `<C-Left>`/`<C-Right>`/`<S-Left>`/`<S-Right>`).
/// A fixture that returns `None` here either fails outright or, if listed
/// in [`KNOWN_DEVIATIONS`], is treated the same as one in an unsupported
/// area: skipped, never compared.
///
/// `<` only starts a `<Name>` token when the following character is
/// uppercase *and* a `>` appears later in the string — mirroring vimcode's
/// own `tokenize_keys` (`tests/common/vim_driver.rs`), which is how the
/// corpus was recorded. In every other case `<` is a literal keystroke: the
/// corpus genuinely contains bare `<` (`<<`, shift-left, is two of them;
/// `nvim_input` sees it as `<lt>`).
fn parse_keys(keys: &str) -> Option<Vec<(Key, Modifiers)>> {
    let mut out = Vec::new();
    let mut chars = keys.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '<' {
            out.push((Key::Char(c), Modifiers::default()));
            continue;
        }
        let rest: String = chars.clone().collect();
        let starts_name = chars.peek().is_some_and(|c| c.is_ascii_uppercase());
        if !starts_name || !rest.contains('>') {
            out.push((Key::Char('<'), Modifiers::default()));
            continue;
        }
        let name: String = chars.by_ref().take_while(|&c2| c2 != '>').collect();
        out.push(parse_named_key(&name)?);
    }
    Some(out)
}

fn ctrl_mods() -> Modifiers {
    Modifiers {
        ctrl: true,
        ..Modifiers::default()
    }
}

fn parse_named_key(name: &str) -> Option<(Key, Modifiers)> {
    if let Some(chord) = name.strip_prefix("C-") {
        // `<C-[>` is Vim's other spelling of Escape; every other `<C-x>`
        // is a single lower-case letter/punctuation character held with
        // `Modifiers::ctrl` — the vendored corpus never spells one with
        // more than one character after `C-` besides `[`.
        return match chord {
            "[" => Some((Key::Named(NamedKey::Escape), Modifiers::default())),
            _ => {
                let mut cs = chord.chars();
                let c = cs.next()?;
                cs.next().is_none().then(|| (Key::Char(c), ctrl_mods()))
            }
        };
    }
    let named = match name {
        "Esc" | "Escape" => NamedKey::Escape,
        "CR" | "Enter" | "Return" => NamedKey::Enter,
        "BS" => NamedKey::Backspace,
        "Tab" => NamedKey::Tab,
        "Del" | "Delete" => NamedKey::Delete,
        "Up" => NamedKey::Up,
        "Down" => NamedKey::Down,
        "Left" => NamedKey::Left,
        "Right" => NamedKey::Right,
        "Home" => NamedKey::Home,
        "End" => NamedKey::End,
        _ => return None,
    };
    Some((Key::Named(named), Modifiers::default()))
}

#[cfg(test)]
mod key_notation_tests {
    use super::*;

    fn plain(k: Key) -> (Key, Modifiers) {
        (k, Modifiers::default())
    }

    #[test]
    fn a_bare_less_than_is_two_literal_keys_not_an_unclosed_name() {
        // "<<" is Vim's shift-left, not a dangling `<Name>` — nvim records
        // it as two keystrokes, each sent as `<lt>`.
        assert_eq!(
            parse_keys("<<"),
            Some(vec![plain(Key::Char('<')), plain(Key::Char('<'))])
        );
    }

    #[test]
    fn a_less_than_followed_by_an_uppercase_name_and_a_literal_less_than() {
        // The ex command `:<<CR>` runs `:<` (a lowercase-leading, so
        // literal, `<`) then presses `<CR>`.
        assert_eq!(
            parse_keys(":<<CR>"),
            Some(vec![
                plain(Key::Char(':')),
                plain(Key::Char('<')),
                plain(Key::Named(NamedKey::Enter)),
            ])
        );
    }

    #[test]
    fn marks_and_ex_ranges_keep_their_literal_angle_brackets() {
        // "'<,'>d<CR>" names the visual-selection range `'<,'>`; neither `<`
        // starts a name (a lowercase char follows each one), only the
        // trailing `<CR>` does.
        assert_eq!(
            parse_keys("'<,'>d<CR>"),
            Some(vec![
                plain(Key::Char('\'')),
                plain(Key::Char('<')),
                plain(Key::Char(',')),
                plain(Key::Char('\'')),
                plain(Key::Char('>')),
                plain(Key::Char('d')),
                plain(Key::Named(NamedKey::Enter)),
            ])
        );
    }

    #[test]
    fn ctrl_bracket_is_escape() {
        assert_eq!(
            parse_keys("<C-[>"),
            Some(vec![plain(Key::Named(NamedKey::Escape))])
        );
    }

    #[test]
    fn other_ctrl_chords_carry_the_ctrl_modifier() {
        assert_eq!(
            parse_keys("<C-w>"),
            Some(vec![(Key::Char('w'), ctrl_mods())])
        );
    }

    #[test]
    fn a_ctrl_chord_naming_more_than_one_character_is_unsupported() {
        assert_eq!(parse_keys("<C-foo>"), None);
    }
}

// ---------------------------------------------------------------------
// `setup` -> `HostContext` (`tests/corpus/README.md`'s narrow
// `vim.o.<name>=<value>` subset; `vim.g.mapleader`/`vim.keymap.set` lines
// name mappings this crate doesn't implement and are left unmapped).
// ---------------------------------------------------------------------

fn host_context_from_setup(setup: &str) -> HostContext {
    let mut ctx = HostContext::default();
    for line in setup.lines() {
        let Some(rest) = line.trim().strip_prefix("vim.o.") else {
            continue;
        };
        let Some((name, value)) = rest.split_once('=') else {
            continue;
        };
        let value = unquote(value.trim());
        match name.trim() {
            "shiftwidth" => assign_usize(&mut ctx.shiftwidth, &value),
            "tabstop" => assign_usize(&mut ctx.tabstop, &value),
            "expandtab" => ctx.expandtab = parse_lua_bool(&value),
            "iskeyword" => ctx.iskeyword = value,
            "whichwrap" => ctx.whichwrap = value,
            "startofline" => ctx.startofline = parse_lua_bool(&value),
            "joinspaces" => ctx.joinspaces = parse_lua_bool(&value),
            "autoindent" => {
                ctx.autoindent = parse_lua_bool(&value).then_some(quadraui_vim::default_autoindent);
            }
            "nrformats" => {
                ctx.nrformats = value
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
            }
            "ignorecase" => ctx.ignorecase = parse_lua_bool(&value),
            "smartcase" => ctx.smartcase = parse_lua_bool(&value),
            "wrapscan" => ctx.wrapscan = parse_lua_bool(&value),
            // Not read by this crate's current grammar (cindent,
            // backspace, completeopt, fold*, hidden, magic, showmatch,
            // smartindent, smarttab, softtabstop, wrap, …).
            _ => {}
        }
    }
    ctx
}

fn assign_usize(field: &mut usize, value: &str) {
    if let Ok(n) = value.parse() {
        *field = n;
    }
}

fn parse_lua_bool(value: &str) -> bool {
    value == "true"
}

fn unquote(value: &str) -> String {
    let bytes = value.as_bytes();
    if bytes.len() >= 2 && (value.starts_with('\'') || value.starts_with('"')) {
        let quote = bytes[0];
        if bytes[bytes.len() - 1] == quote {
            return value[1..value.len() - 1].to_string();
        }
    }
    value.to_string()
}

// ---------------------------------------------------------------------
// A minimal reference host: applies the `Effect::Undo`/`Effect::Redo`/
// `Effect::UndoGroupBegin`/`Effect::UndoGroupEnd` a real host's undo
// storage would, so the UNDO-area fixtures exercise those effects rather
// than this runner silently discarding them. Mirrors
// `quadraui_editor::document::undo`'s linear `UndoStack`: one snapshot per
// committed group, holding the buffer text alone — no cursor. The cursor
// a `u`/`Ctrl-R`/`U` lands on after undo/redo is `VimEngine`'s own job (it
// sets it, from `` `[ ``, in the same key dispatch that returns
// `Effect::Undo`/`Effect::Redo`, before this reference host ever sees the
// effect), so restoring a historical cursor here would clobber it — the
// host only clamps whatever the engine already set into the
// just-restored buffer's bounds, the same way
// `Editor::clamp_views_to_document` does.
// ---------------------------------------------------------------------

type Snapshot = String;

#[derive(Default)]
struct UndoHistory {
    past: Vec<Snapshot>,
    future: Vec<Snapshot>,
    group_depth: usize,
    group_start: Option<Snapshot>,
}

impl UndoHistory {
    fn begin_group(&mut self, snapshot: Snapshot) {
        if self.group_depth == 0 {
            self.group_start = Some(snapshot);
        }
        self.group_depth += 1;
    }

    fn end_group(&mut self, snapshot: Snapshot) {
        self.group_depth = self.group_depth.saturating_sub(1);
        if self.group_depth == 0 {
            if let Some(before) = self.group_start.take() {
                if before != snapshot {
                    self.past.push(before);
                    self.future.clear();
                }
            }
        }
    }

    fn undo(&mut self, current: Snapshot) -> Option<Snapshot> {
        if self.group_depth > 0 {
            return None;
        }
        let prior = self.past.pop()?;
        self.future.push(current);
        Some(prior)
    }

    fn redo(&mut self, current: Snapshot) -> Option<Snapshot> {
        if self.group_depth > 0 {
            return None;
        }
        let next = self.future.pop()?;
        self.past.push(current);
        Some(next)
    }
}

/// Clamps every selection in `sels` into `buf`'s current bounds, the same
/// "a Normal-mode cursor always sits on a character, never past the last
/// one" rule every other Normal-mode landing in this crate already uses
/// (`operator::clamp_cursor_col`) — a real host's own `Effect::Undo`/
/// `Effect::Redo` handling restores the buffer and then needs exactly
/// this to land a mark that was only ever valid in the pre-undo buffer
/// (`` `[ `` on an append whose typed text undo just erased) back inside
/// the smaller one it just restored.
fn clamp_selections_to_buffer(mut sels: Selections, buf: &VecBuffer) -> Selections {
    let last = buf.line_count().saturating_sub(1);
    let clamp = |pos: Pos| -> Pos {
        let line = pos.line.min(last);
        Pos::new(line, pos.col.min(buf.line_len(line).saturating_sub(1)))
    };
    sels.map(|sel| Selection::new(clamp(sel.anchor), clamp(sel.head)));
    sels
}

/// Drives one key through `engine`, wrapping it in its own undo group the
/// same way `quadraui_editor::view::Editor::drive_keymap` wraps every
/// `Keymap::handle_key` call — opened *before* the key does anything and
/// closed *after*, so a key with no `Effect::UndoGroupBegin`/`End` of its
/// own (a plain `x`) still becomes one committed step, and a key that
/// does emit its own pair (vim's `o`/`O`, an Insert session spanning many
/// calls) nests inside this outer one without widening it. Returns every
/// other effect unchanged, in order — [`Effect::Undo`]/[`Effect::Redo`]
/// among them, deliberately *not* handled by this function: the real host
/// only reads those once its own wrapping has already closed (see
/// `Editor::handle_key`'s `drive_keymap` then `apply_effects`), so an
/// `Effect::Undo` returned by `u` itself is never mistaken for a group
/// still open around the key that emitted it.
fn drive_key_through_history(
    engine: &mut VimEngine,
    buf: &mut VecBuffer,
    ctx: &HostContext,
    history: &mut UndoHistory,
    key: Key,
    mods: Modifiers,
) -> Vec<Effect> {
    history.begin_group(buf.text());
    let effects = engine.handle_key_mod(buf, ctx, key, mods);
    let mut remaining = Vec::with_capacity(effects.len());
    for effect in effects {
        match effect {
            Effect::UndoGroupBegin => history.begin_group(buf.text()),
            Effect::UndoGroupEnd => history.end_group(buf.text()),
            other => remaining.push(other),
        }
    }
    history.end_group(buf.text());
    remaining
}

/// Applies whichever of `effects` this reference host understands
/// (`Effect::Undo`/`Effect::Redo`) and discards the rest (this runner
/// asserts on buffer text, mode and selections only — see
/// [`Fixture::expect`]'s own doc comment on `effects`). Called after
/// [`drive_key_through_history`]'s own wrapping has already closed, same
/// as the real host's `apply_effects` running after `drive_keymap`.
fn apply_undo_redo_effects(
    engine: &mut VimEngine,
    buf: &mut VecBuffer,
    history: &mut UndoHistory,
    effects: Vec<Effect>,
) {
    for effect in effects {
        match effect {
            Effect::Undo { count } => {
                for _ in 0..count {
                    let current = buf.text();
                    let Some(text) = history.undo(current) else {
                        break;
                    };
                    *buf = VecBuffer::from_text(&text);
                    let sels = engine.selections().clone();
                    engine.set_selections(clamp_selections_to_buffer(sels, buf));
                }
            }
            Effect::Redo { count } => {
                for _ in 0..count {
                    let current = buf.text();
                    let Some(text) = history.redo(current) else {
                        break;
                    };
                    *buf = VecBuffer::from_text(&text);
                    let sels = engine.selections().clone();
                    engine.set_selections(clamp_selections_to_buffer(sels, buf));
                }
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------
// Running one fixture.
// ---------------------------------------------------------------------

fn build_selections(specs: &[SelectionSpec]) -> Selections {
    let mut specs = specs.iter();
    let first = specs.next().map_or_else(
        || Selection::cursor(Pos::default()),
        |s| Selection::new(s.anchor.into(), s.head.into()),
    );
    let mut sels = Selections::single(first);
    for spec in specs {
        sels.push(Selection::new(spec.anchor.into(), spec.head.into()));
    }
    sels
}

/// Infers whether a fixture starts in Normal or (charwise) Visual mode from
/// whether its primary selection is collapsed. No vendored fixture today
/// starts with an open linewise or blockwise selection, so this can't yet
/// mis-seed one as charwise; a fixture that does would need its own
/// `initial_mode` field rather than this inference.
fn initial_mode(selections: &Selections) -> Mode {
    let primary = selections.primary();
    if primary.anchor == primary.head {
        Mode::Normal
    } else {
        Mode::Visual(VisualKind::Char)
    }
}

fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Normal => "normal",
        Mode::Insert => "insert",
        Mode::Visual(VisualKind::Char) => "visual",
        Mode::Visual(VisualKind::Line) => "visual_line",
        Mode::Visual(VisualKind::Block) => "visual_block",
        // `Mode` is `#[non_exhaustive]`; a future variant has no
        // `expect.mode` spelling yet, so no fixture can claim it.
        _ => "unsupported",
    }
}

/// Runs `fixture` against a fresh `VimEngine` + `VecBuffer`, returning
/// `Ok(())` on an exact match of `expect` or `Err(reason)` describing the
/// first mismatch. `Err` also covers "can't even be attempted" (an
/// unsupported key, an `expect.regs`/`effects` assertion, or an
/// `expect.mode` this crate's `Mode` can't name).
fn run_fixture(fixture: &Fixture) -> Result<(), String> {
    if fixture.expect.regs.is_some() {
        return Err("expect.regs: this runner never asserts the final register state".to_string());
    }
    let keys = parse_keys(&fixture.keys).ok_or("unsupported key notation in `keys`")?;
    let ctx = host_context_from_setup(&fixture.setup);
    let mut buf = VecBuffer::from_text(&fixture.lines.join("\n"));
    let selections = build_selections(&fixture.selections);
    let mode = initial_mode(&selections);
    let mut engine = VimEngine::from_state(mode, selections);
    let mut history = UndoHistory::default();
    for (key, mods) in keys {
        let remaining =
            drive_key_through_history(&mut engine, &mut buf, &ctx, &mut history, key, mods);
        apply_undo_redo_effects(&mut engine, &mut buf, &mut history, remaining);
    }

    let got_text = buf.text();
    let want_text = fixture.expect.lines.join("\n");
    if got_text != want_text {
        return Err(format!("lines: got {got_text:?}, want {want_text:?}"));
    }

    let got_mode = mode_name(engine.mode());
    if got_mode != fixture.expect.mode {
        return Err(format!(
            "mode: got {got_mode:?}, want {:?}",
            fixture.expect.mode
        ));
    }

    let got_sels: Vec<(Pos, Pos)> = engine
        .selections()
        .iter()
        .map(|s| (s.anchor, s.head))
        .collect();
    let want_sels: Vec<(Pos, Pos)> = fixture
        .expect
        .selections
        .iter()
        .map(|s| (s.anchor.into(), s.head.into()))
        .collect();
    if got_sels != want_sels {
        return Err(format!("selections: got {got_sels:?}, want {want_sels:?}"));
    }

    Ok(())
}

// ---------------------------------------------------------------------
// The bidirectional gate: what one run result + one deviation-list
// membership means for the suite, factored out of the test loop below so
// it has its own unit tests independent of any real corpus case.
// ---------------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    /// Passed, and wasn't expected to deviate — counts towards the area's
    /// pass total.
    Pass,
    /// Listed in `KNOWN_DEVIATIONS` and still fails, as expected.
    ExpectedDeviation,
    /// Listed in `KNOWN_DEVIATIONS` but now passes — the list is stale and
    /// must shrink.
    StaleDeviation,
    /// Not listed anywhere and fails — a regression.
    Regression(String),
}

fn classify(result: Result<(), String>, is_known_deviation: bool) -> Outcome {
    match (result, is_known_deviation) {
        (Ok(()), false) => Outcome::Pass,
        (Ok(()), true) => Outcome::StaleDeviation,
        (Err(_), true) => Outcome::ExpectedDeviation,
        (Err(reason), false) => Outcome::Regression(reason),
    }
}

// ---------------------------------------------------------------------
// The test.
// ---------------------------------------------------------------------

#[test]
fn vim_corpus_conformance() {
    let mut problems = Vec::new();
    let mut seen_smoke: HashSet<(&str, String)> = HashSet::new();
    let mut seen_deviations: HashSet<(&str, String)> = HashSet::new();
    let mut summary = String::new();

    for &(area, toml_src) in AREAS {
        let cases: Vec<Fixture> = match toml::from_str::<CorpusFile>(toml_src) {
            Ok(file) => file.cases,
            Err(e) => {
                problems.push(format!("{area}: failed to parse vendored TOML: {e}"));
                continue;
            }
        };
        let total = cases.len();
        let area_unsupported = EXPECTED_UNSUPPORTED_AREAS.contains(&area);
        let mut passed = 0usize;
        let mut deviations_here = 0usize;

        for fixture in &cases {
            let label = fixture.label.as_str();
            let in_smoke_subset = SMOKE_SUBSET.contains(&(area, label));
            if in_smoke_subset {
                seen_smoke.insert((area, label.to_string()));
            }
            if area_unsupported && !in_smoke_subset {
                continue;
            }

            let result = run_fixture(fixture);
            let is_known_deviation = KNOWN_DEVIATIONS.contains(&(area, label));
            if is_known_deviation {
                seen_deviations.insert((area, label.to_string()));
            }

            match classify(result, is_known_deviation) {
                Outcome::Pass => passed += 1,
                Outcome::StaleDeviation => {
                    problems.push(format!(
                        "{area}: '{label}' is listed in KNOWN_DEVIATIONS but now passes — remove it"
                    ));
                }
                Outcome::ExpectedDeviation => {
                    deviations_here += 1;
                }
                Outcome::Regression(reason) => {
                    problems.push(format!(
                        "{area}: '{label}' failed and is not a known deviation: {reason}"
                    ));
                }
            }
        }

        let _ = writeln!(
            summary,
            "{} {passed}/{total}{}",
            area.to_uppercase(),
            if area_unsupported {
                " (area not yet implemented)".to_string()
            } else if deviations_here > 0 {
                format!(" ({deviations_here} known deviation(s))")
            } else {
                String::new()
            }
        );
    }
    print!("{summary}");

    for &(area, label) in SMOKE_SUBSET {
        if !seen_smoke.contains(&(area, label.to_string())) {
            problems.push(format!(
                "SMOKE_SUBSET names '{label}' in area '{area}', but no such case was found in the vendored corpus"
            ));
        }
    }
    for &(area, label) in KNOWN_DEVIATIONS {
        if !seen_deviations.contains(&(area, label.to_string())) {
            problems.push(format!(
                "KNOWN_DEVIATIONS names '{label}' in area '{area}', but it was never run (not found, or its area is unsupported and it isn't in SMOKE_SUBSET)"
            ));
        }
    }

    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

// ---------------------------------------------------------------------
// Drift check: a recorded per-file manifest (`corpus/VENDORED.toml`) pins
// each vendored file's case count and content hash as of the vimcode
// commit it was copied from. `vendored_corpus_matches_manifest` (always
// run, no network) fails the moment a vendored file and the manifest
// disagree — a hand-edit of a vendored file, a re-vendor that touched the
// files but not the manifest, or vice versa. `vendored_corpus_is_not_behind_vimcode`
// (`#[ignore]`d — needs network and a `git` binary) shallow-clones vimcode
// itself and fails if any area's case count there now exceeds what's
// vendored here, or if vimcode has an area this crate doesn't vendor at
// all yet — see `corpus/README.md` for how to run it.
// ---------------------------------------------------------------------

mod drift {
    use std::fmt::Write as _;

    use serde::Deserialize;

    use super::AREAS;

    /// 64-bit FNV-1a: fast, dependency-free, and stable across Rust
    /// versions (unlike `std::hash::DefaultHasher`, whose algorithm isn't
    /// guaranteed to stay the same) — the only properties a checked-in
    /// manifest needs.
    pub(super) fn fnv1a64(bytes: &[u8]) -> u64 {
        const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
        const PRIME: u64 = 0x0000_0100_0000_01b3;
        let mut hash = OFFSET_BASIS;
        for &byte in bytes {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(PRIME);
        }
        hash
    }

    #[derive(Debug, Deserialize)]
    struct Manifest {
        #[allow(dead_code)]
        vimcode_commit: String,
        files: std::collections::BTreeMap<String, ManifestEntry>,
    }

    #[derive(Debug, Deserialize, PartialEq, Eq)]
    struct ManifestEntry {
        cases: usize,
        fnv1a64: String,
    }

    fn manifest() -> Manifest {
        toml::from_str(include_str!("corpus/VENDORED.toml"))
            .expect("corpus/VENDORED.toml must parse as the drift-check manifest shape")
    }

    fn case_count(toml_src: &str) -> usize {
        #[derive(Deserialize)]
        struct Counted {
            #[serde(default, rename = "case")]
            case: Vec<toml::Value>,
        }
        toml::from_str::<Counted>(toml_src)
            .expect("vendored corpus file must parse")
            .case
            .len()
    }

    #[test]
    fn vendored_corpus_matches_manifest() {
        let manifest = manifest();
        let mut problems = Vec::new();

        for &(area, toml_src) in AREAS {
            let file = format!("{area}.toml");
            let Some(entry) = manifest.files.get(&file) else {
                problems.push(format!(
                    "{file}: vendored and in AREAS, but corpus/VENDORED.toml has no entry for it"
                ));
                continue;
            };
            let got_cases = case_count(toml_src);
            if got_cases != entry.cases {
                problems.push(format!(
                    "{file}: has {got_cases} case(s), manifest says {} — re-run the manifest regeneration in corpus/README.md",
                    entry.cases
                ));
            }
            let got_hash = format!("{:016x}", fnv1a64(toml_src.as_bytes()));
            if got_hash != entry.fnv1a64 {
                problems.push(format!(
                    "{file}: content hash {got_hash} doesn't match the manifest's {} — vendored byte-for-byte from vimcode, or the manifest is stale",
                    entry.fnv1a64
                ));
            }
        }

        for file in manifest.files.keys() {
            let area = file.strip_suffix(".toml").unwrap_or(file);
            if !AREAS.iter().any(|&(a, _)| a == area) {
                problems.push(format!(
                    "corpus/VENDORED.toml lists {file}, but no such area is wired into AREAS in tests/conformance.rs"
                ));
            }
        }

        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// Needs network and a `git` binary — not run by a plain `cargo test`.
    /// Shallow-clones vimcode at `HEAD` into a fresh temp directory (never
    /// the sibling checkout this process can't see inside a worktree) and
    /// compares its `tests/corpus/*.toml` case counts against this crate's
    /// own, catching the corpus moving on upstream without a re-vendor
    /// here. Run it explicitly: `cargo test -p quadraui-vim --test
    /// conformance -- --ignored vendored_corpus_is_not_behind_vimcode`
    /// (see corpus/README.md).
    #[test]
    #[ignore = "needs network + git; run explicitly or from a scheduled job"]
    fn vendored_corpus_is_not_behind_vimcode() {
        let dir = std::env::temp_dir().join(format!(
            "quadraui-vim-corpus-drift-check-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let status = std::process::Command::new("git")
            .args([
                "clone",
                "--depth",
                "1",
                "https://github.com/JDonaghy/vimcode.git",
                dir.to_str().expect("temp dir path must be valid utf-8"),
            ])
            .status()
            .expect("git must be on PATH to run this check");
        assert!(status.success(), "git clone of vimcode failed");

        let corpus_dir = dir.join("tests/corpus");
        let mut problems = Vec::new();
        let vendored: std::collections::BTreeMap<&str, usize> = AREAS
            .iter()
            .map(|&(area, toml_src)| (area, case_count(toml_src)))
            .collect();

        for entry in std::fs::read_dir(&corpus_dir).expect("vimcode's tests/corpus must exist") {
            let entry = entry.expect("readable dir entry");
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("toml") {
                continue;
            }
            let area = path
                .file_stem()
                .and_then(|s| s.to_str())
                .expect("utf-8 file stem")
                .to_string();
            let upstream_src = std::fs::read_to_string(&path).expect("readable corpus file");
            let upstream_cases = case_count(&upstream_src);
            match vendored.get(area.as_str()) {
                None => problems.push(format!(
                    "{area}.toml: {upstream_cases} case(s) upstream in vimcode, but this crate vendors no such area at all"
                )),
                Some(&vendored_cases) if vendored_cases < upstream_cases => {
                    problems.push(format!(
                        "{area}.toml: vendored copy has {vendored_cases} case(s), vimcode now has {upstream_cases} — re-vendor (corpus/README.md)"
                    ))
                }
                Some(_) => {}
            }
        }

        let _ = std::fs::remove_dir_all(&dir);
        let mut report = String::new();
        for p in &problems {
            let _ = writeln!(report, "{p}");
        }
        assert!(problems.is_empty(), "{report}");
    }
}

// ---------------------------------------------------------------------
// Unit tests for the bidirectional gate itself, over small synthetic
// fixtures rather than the real corpus — so the gate's own behaviour is
// pinned independent of which real cases happen to pass today.
// ---------------------------------------------------------------------

#[cfg(test)]
mod gate_tests {
    use super::*;

    fn passing_fixture() -> Fixture {
        // `x` on "ab" deletes 'a', cursor stays at col 0 on 'b'.
        Fixture {
            label: "gate:x deletes first char".to_string(),
            lines: vec!["ab".to_string()],
            keys: "x".to_string(),
            setup: String::new(),
            selections: vec![SelectionSpec {
                anchor: PosSpec { line: 0, col: 0 },
                head: PosSpec { line: 0, col: 0 },
            }],
            expect: Expect {
                lines: vec!["b".to_string()],
                selections: vec![SelectionSpec {
                    anchor: PosSpec { line: 0, col: 0 },
                    head: PosSpec { line: 0, col: 0 },
                }],
                mode: "normal".to_string(),
                regs: None,
                effects: None,
            },
        }
    }

    fn failing_fixture() -> Fixture {
        // Same as `passing_fixture` but `expect.lines` names a result `x`
        // never produces, so `run_fixture` always returns `Err`.
        let mut fixture = passing_fixture();
        fixture.label = "gate:deliberately wrong expectation".to_string();
        fixture.expect.lines = vec!["not what x produces".to_string()];
        fixture
    }

    #[test]
    fn a_correct_fixture_runs_clean() {
        assert_eq!(run_fixture(&passing_fixture()), Ok(()));
    }

    #[test]
    fn a_wrong_expectation_fails() {
        assert!(run_fixture(&failing_fixture()).is_err());
    }

    #[test]
    fn removing_a_case_from_expected_unsupported_keeps_it_green_when_it_passes() {
        // A future story deleting an area from `EXPECTED_UNSUPPORTED_AREAS`
        // unskips every case in it; one that already matches `VimEngine`'s
        // behaviour, and isn't listed in `KNOWN_DEVIATIONS`, must classify
        // as a plain pass and never fail the suite.
        let result = run_fixture(&passing_fixture());
        assert_eq!(classify(result, false), Outcome::Pass);
    }

    #[test]
    fn adding_a_passing_case_to_known_deviations_turns_the_suite_red() {
        // The other half of the bidirectional gate: a case `expect`s a
        // deviation, but actually passes, must come back as the "list is
        // stale" outcome, not get silently treated as expected — exactly
        // what `vim_corpus_conformance` turns into a failed `assert!`.
        let result = run_fixture(&passing_fixture());
        assert_eq!(classify(result, true), Outcome::StaleDeviation);
    }

    #[test]
    fn a_listed_deviation_that_still_fails_does_not_fail_the_suite() {
        let result = run_fixture(&failing_fixture());
        assert_eq!(classify(result, true), Outcome::ExpectedDeviation);
    }

    #[test]
    fn an_unlisted_failure_is_a_regression() {
        let result = run_fixture(&failing_fixture());
        assert!(matches!(classify(result, false), Outcome::Regression(_)));
    }
}
