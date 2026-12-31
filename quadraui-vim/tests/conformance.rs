//! Conformance runner over the vendored, Neovim-derived corpus in
//! `tests/corpus/*.toml` — see `tests/corpus/README.md` for where it comes
//! from and its fixture shape.
//!
//! `VimEngine`'s grammar is a small, documented subset of Vim
//! (`quadraui-vim/src/engine.rs`'s module doc), so most of this corpus
//! still fails against it. Every case in every area runs — there is no
//! wholesale, by-area skip — and [`KNOWN_DEVIATIONS`] lists each one that
//! doesn't yet match Neovim's recorded `expect`, by its own label, with a
//! comment explaining why. The list is bidirectional: an entry that stops
//! matching reality (a case that now passes despite being listed, or a
//! listed label that no longer exists in the vendored corpus) fails the
//! test, so it can only shrink honestly.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;
use std::rc::Rc;

use quadraui_text::{
    Effect, FoldAction, Key, Modifiers, NamedKey, Pos, Range, Selection, Selections, TextBuffer,
    VecBuffer,
};
use quadraui_vim::{HostContext, HostHooks, Mode, VimEngine, VisualKind};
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
    /// Register name (`"`, `a`-`z`, `0`-`9`, …) → its expected content,
    /// asserted against [`VimEngine::register`] when present. Omitted
    /// entirely by every vendored fixture today (`vimcode`'s own exporter
    /// doesn't record registers — see `tests/corpus/README.md`), but the
    /// shape mirrors vimcode's: a case naming one here only constrains the
    /// registers it names, not every register this crate happens to hold.
    #[serde(default)]
    regs: BTreeMap<String, RegSpec>,
    /// The viewport's top row ([`VimEngine::scroll_top`]) after `keys`
    /// runs, asserted when present. No vendored fixture names it today —
    /// the SCROLL area only records the cursor's own landing line — but a
    /// fixture that did would be checked the same as `lines`/`selections`.
    #[serde(default)]
    scroll_top: Option<usize>,
    /// Reserved; `tests/vim_corpus.rs` on the vimcode side parses this but
    /// asserts nothing concrete about it either. Deserialised (so a
    /// fixture that sets it still parses) but never read — not `dead_code`
    /// in the usual sense, so it's named explicitly rather than silenced.
    #[serde(default)]
    #[allow(dead_code)]
    effects: Option<toml::Value>,
}

/// One `expect.regs` entry: a register's expected content and put-shape
/// (`tests/corpus/README.md`'s `regs` field — a table of register name →
/// `{ text, type }`, `type` one of `"charwise"`/`"linewise"`/`"blockwise"`).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RegSpec {
    text: String,
    #[serde(rename = "type")]
    kind: String,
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

/// Every case that runs (which, since there's no by-area skip, is every
/// case in every vendored file) but doesn't currently match Neovim's
/// recorded `expect`. Bidirectional: a label here that starts passing must
/// be deleted, same as vimcode's own per-driver gate
/// (`tests/corpus/README.md`).
const KNOWN_DEVIATIONS: &[(&str, &str)] = &[
    // ---------------------------------------------------------------
    // `abbrev`: every vendored fixture defines its abbreviation with
    // `:iabbrev`/`:cabbrev` typed as real keystrokes, which needs
    // command-line mode — the same no-ex-command-grammar gap as every
    // `ex`-area fixture below. `HostHooks::abbrev_lookup` itself (a
    // host-supplied word → expansion table) is implemented and unit-tested
    // directly in `src/insert.rs`; this corpus just can't reach it.
    // ---------------------------------------------------------------
    ("abbrev", "abbrev:full-id expands on trigger char"),
    ("abbrev", "abbrev:end-id expands on trigger char"),
    ("abbrev", "abbrev:expands on Esc with nothing typed after"),
    ("abbrev", "abbrev:expands on CR"),
    (
        "abbrev",
        "abbrev:cabbrev on the command line runs the expanded command",
    ),
    ("abbrev", "abbrev:2-char :ia prefix defines an iabbrev"),
    ("abbrev", "abbrev:2-char :ca prefix defines a cabbrev"),
    // ---------------------------------------------------------------
    // `bool_opt`.
    // ---------------------------------------------------------------

    // `'magic'`/`'nomagic'` toggles how literal `.`/`*`/`[`/… are inside a
    // search pattern (`:h magic`) — not a `HostContext` option this crate
    // reads; `vim_regex` always parses in the `'magic'` grammar.
    (
        "bool_opt",
        "bool_opt:nomagic search treats '.' as a literal dot",
    ),
    // `:s` itself — this crate has no ex-command grammar, same gap as
    // every `sub:`/`ex:`-labelled fixture in the `ex` area below.
    (
        "bool_opt",
        "bool_opt:magic :s treats '.' as any-char wildcard",
    ),
    (
        "bool_opt",
        "bool_opt:nomagic :s still substitutes an escaped \\.",
    ),
    // `'smartindent'`/`'cindent'` aren't implemented: `HostContext::autoindent`
    // only copies the previous line's leading whitespace (`:h
    // autoindent`), it doesn't apply C-style brace/`#`-column indentation
    // rules at all.
    (
        "bool_opt",
        "bool_opt:smartindent alone (no autoindent) indents after '{'",
    ),
    (
        "bool_opt",
        "bool_opt:cindent alone (no autoindent) indents after '{'",
    ),
    (
        "bool_opt",
        "bool_opt:cindent alone outdents a lone closing brace",
    ),
    (
        "bool_opt",
        "bool_opt:cindent alone moves a typed '#' to column 0",
    ),
    // ---------------------------------------------------------------
    // `ex`: every one of these fixtures drives a `:`-command (`:s`, `:g`,
    // `:t`/`:m`/`:co`, `:d`/`:y`/`:pu`, `:>`/`:<`, `:sort`, `:retab`,
    // `:undo`, a bare line-address jump, `:normal`, `:!`, `:enew`,
    // `:earlier`, `:startinsert`, …) — this crate has no ex-command
    // grammar at all yet. `VimEngine::handle_key_mod` forwards a `:`
    // keystroke and everything typed after it as literal `Key::Char`s with
    // no special handling, so the colon and the rest of the line type into
    // the buffer (or, past the buffer's end, do nothing) instead of
    // opening a command line, and `<CR>` never runs anything. The grammar
    // itself is a separate, later issue; this list exists so each case is
    // accounted for individually rather than by one wholesale area skip.
    // ---------------------------------------------------------------
    ("ex", "sub:basic"),
    ("ex", "sub:g"),
    ("ex", "sub:gdefault makes plain sub global"),
    ("ex", "sub:gdefault g flag toggles back to first-only"),
    ("ex", "sub:%"),
    ("ex", "sub:%g cursor"),
    ("ex", "sub:2,3"),
    ("ex", "sub:.,+1"),
    ("ex", "sub:.,$"),
    ("ex", "sub:'a,'b"),
    ("ex", "sub:'<,'> auto"),
    ("ex", "sub:'<,'> explicit"),
    ("ex", "sub:i flag"),
    ("ex", "sub:I flag with ic"),
    ("ex", "sub:ic applies"),
    ("ex", "sub:& flag"),
    ("ex", "sub:&&"),
    ("ex", "sub:& cmd"),
    ("ex", "sub:backrefs"),
    ("ex", "sub:\\v groups"),
    ("ex", "sub:pattern backref"),
    ("ex", "sub:& in replacement"),
    ("ex", "sub:\\0"),
    ("ex", "sub:\\U&"),
    ("ex", "sub:\\u&"),
    ("ex", "sub:\\L"),
    ("ex", "sub:\\U..\\E"),
    ("ex", "sub:\\r newline"),
    ("ex", "sub:\\t"),
    ("ex", "sub:alternation"),
    ("ex", "sub:\\zs"),
    ("ex", "sub:\\ze"),
    ("ex", "sub:\\@= lookahead"),
    ("ex", "sub:\\_s spans lines"),
    ("ex", "sub:~ prev replacement"),
    ("ex", "sub:# delimiter"),
    ("ex", "sub:empty replacement"),
    ("ex", "sub:no trailing slash"),
    ("ex", "sub:no replacement"),
    ("ex", "sub:empty pattern last search"),
    ("ex", "sub:count"),
    ("ex", "sub:range + count"),
    ("ex", "sub:trailing ws"),
    ("ex", "sub:^ anchor"),
    ("ex", "sub:$ anchor"),
    ("ex", "sub:.*"),
    ("ex", "sub:literal dot"),
    ("ex", "sub:bar chain"),
    ("ex", "sub:cursor after"),
    ("ex", "sub:\\n multiline"),
    ("ex", "sub:\\{2}"),
    ("ex", "sub:[] class"),
    ("ex", "sub:\\w\\+"),
    ("ex", "sub:\\< \\>"),
    ("ex", "sub:\\{-}"),
    ("ex", "sub:\\u\\1 swap words"),
    ("ex", "sub:%s cursor at end"),
    ("ex", "sub:s on empty match ^"),
    ("ex", "sub:$ anchor g"),
    ("ex", "sub:x* g on empty"),
    ("ex", "sub:& with \\n in pattern"),
    ("ex", "sub:\\r in middle then cursor"),
    ("ex", "sub:\\= escaped slash"),
    ("ex", "sub:\\/ in replacement"),
    ("ex", "sub:& literal via \\&"),
    ("ex", "sub:~ literal via \\~"),
    ("ex", "sub:whole line"),
    ("ex", "sub:c y n y y"),
    ("ex", "sub:c decline all"),
    ("ex", "sub:c quit early"),
    ("ex", "sub:c 'a' fills remaining"),
    ("ex", "sub:c 'l' replaces then quits"),
    ("ex", "g:d"),
    ("ex", "g:s"),
    ("ex", "g:!"),
    ("ex", "g:v"),
    ("ex", "g:normal"),
    ("ex", "g:m0 reverse"),
    ("ex", "g:^$ d"),
    ("ex", "g:t$"),
    ("ex", "g:cursor after"),
    ("ex", "g:j"),
    ("ex", "g:range"),
    ("ex", "g:delimiter"),
    ("ex", "g:normal dd"),
    ("ex", "g:+1d"),
    ("ex", "g:s// reuse pattern"),
    ("ex", "g:normal with count"),
    ("ex", "g:copy to end reversed order"),
    ("ex", "g:d with count"),
    ("ex", "g:normal @a"),
    ("ex", "g:.,+1j"),
    ("ex", "ex:t."),
    ("ex", "ex:t0"),
    ("ex", "ex:t$"),
    ("ex", "ex:2t0"),
    ("ex", "ex:m0"),
    ("ex", "ex:m$"),
    ("ex", "ex:m+1"),
    ("ex", "ex:m-2"),
    ("ex", "ex:2,3m0"),
    ("ex", "ex:2,3m$"),
    ("ex", "ex:1,2t$"),
    ("ex", "ex:1co$"),
    ("ex", "ex:d"),
    ("ex", "ex:2d"),
    ("ex", "ex:2,3d"),
    ("ex", "ex:d a then \"ap"),
    ("ex", "ex:d 2"),
    ("ex", "ex:2,3y p"),
    ("ex", "ex:y a"),
    ("ex", "ex:pu"),
    ("ex", "ex:pu!"),
    ("ex", "ex:put a"),
    ("ex", "ex:2put"),
    ("ex", "ex:0put"),
    ("ex", "ex:put charwise reg"),
    ("ex", "ex:j"),
    ("ex", "ex:1,3j"),
    ("ex", "ex:j!"),
    ("ex", "ex:j 3"),
    ("ex", "ex:delete"),
    ("ex", "ex:move0"),
    ("ex", "ex:copy$"),
    ("ex", "ex:join"),
    ("ex", "ex:yank a"),
    ("ex", "ex:>"),
    ("ex", "ex:>>"),
    ("ex", "ex:2,3>"),
    ("ex", "ex:<"),
    ("ex", "ex:> 2"),
    ("ex", "ex:sort"),
    ("ex", "ex:sort!"),
    ("ex", "ex:sort n"),
    ("ex", "ex:sort u"),
    ("ex", "ex:sort i"),
    ("ex", "ex:sort mixed case"),
    ("ex", "ex:2,3sort"),
    ("ex", "ex:sort /pat/"),
    ("ex", "ex:sort /pat/ r"),
    ("ex", "ex:sort n non-numbers first"),
    ("ex", "ex:sort cursor"),
    ("ex", "ex:retab"),
    ("ex", "ex:retab!"),
    ("ex", "ex:retab 2"),
    ("ex", "ex:undo"),
    ("ex", "ex:5"),
    ("ex", "ex:$"),
    ("ex", "ex:+2"),
    ("ex", "ex:-1"),
    ("ex", "ex:/foo/"),
    ("ex", "ex:?a?"),
    ("ex", "ex:/foo/+1"),
    ("ex", "ex:/foo/d"),
    ("ex", "ex:/a/,/b/d"),
    ("ex", "ex:.,/foo/d"),
    ("ex", "ex:%d"),
    ("ex", "ex:%j"),
    ("ex", "ex:2ka 'a"),
    ("ex", "ex:2mark a"),
    ("ex", "ex:le"),
    ("ex", "ex:le 4"),
    ("ex", "ex:ri 10"),
    ("ex", "ex:ce 10"),
    ("ex", "ex:normal Ax"),
    ("ex", "ex:%normal Ax"),
    ("ex", "ex:2,3normal I-"),
    ("ex", "ex:normal 2x"),
    ("ex", "ex:normal! Ax"),
    ("ex", "ex:normal cursor"),
    ("ex", "ex:r !echo"),
    ("ex", "ex:%!sort"),
    ("ex", "ex:2;+1d"),
    ("ex", "ex:2,+1d"),
    ("ex", "ex:$-1d"),
    ("ex", "ex:.+2"),
    ("ex", "ex:cursor after :t$"),
    ("ex", "ex:cursor after :m0"),
    ("ex", "ex:cursor after :2d"),
    ("ex", "ex:cursor after :>"),
    ("ex", "ex:cursor after :j"),
    ("ex", "ex:cursor after :%normal"),
    ("ex", "ex:cursor after :g/d"),
    ("ex", "ex:1,2co0"),
    ("ex", "ex:%y then P"),
    ("ex", "ex:d _"),
    ("ex", "ex:y A append"),
    ("ex", "ex:.,.+1d"),
    ("ex", "ex:'<,'>d after v"),
    ("ex", "ex:*d after visual"),
    ("ex", "ex:3 goes col firstnonblank"),
    ("ex", "ex:0"),
    ("ex", "ex:%s then n"),
    ("ex", "ex:s sets last search for n"),
    ("ex", "ex:s cursor col"),
    ("ex", "ex:%s/x/y/g with \\r cursor"),
    ("ex", "ex:norm Ax"),
    ("ex", "ex:ma x"),
    ("ex", "ex:2>3? shift count"),
    ("ex", "ex:< 2"),
    ("ex", "ex:>>> 3 levels"),
    ("ex", "ex:j with range and count"),
    ("ex", "ex:t with range dest ."),
    ("ex", "ex:s on visual block ranges"),
    ("ex", "sub:c y accepts each prompted match (g)"),
    ("ex", "sub:c n skips each prompted match (g)"),
    ("ex", "sub:c a accepts this and all remaining (g)"),
    ("ex", "sub:c q quits after partial replace (g)"),
    ("ex", "sub:c l replaces then quits (g)"),
    ("ex", "sub:c Esc quits after partial replace (g)"),
    (
        "ex",
        "sub:c q quits before any replace, cursor at match (g)",
    ),
    (
        "ex",
        "sub:c Esc quits before any replace, cursor at match (g)",
    ),
    ("ex", "sub:c y accepts first match per line (no g)"),
    ("ex", "sub:c n then y across lines (no g)"),
    ("ex", "sub:c skip counted correctly across buffer (g)"),
    (
        "ex",
        "sub:c plain :s unaffected by confirm gate (regression guard)",
    ),
    (
        "ex",
        "ex:enew abandons a dirty buffer by default ('hidden' is on)",
    ),
    ("ex", "ex:enew! forces past a dirty buffer"),
    ("ex", "ex:earlier 1 undoes one step"),
    ("ex", "ex:startinsert then type"),
    // ---------------------------------------------------------------
    // `fold`: the `'foldmethod'` `marker`/`indent` hierarchy and the
    // `:fold`/`:foldclose`/`:folddoopen`/`:folddoclosed` ex commands — the
    // syntax/indent-derived ranges and ex-command surface are a later
    // issue's own scope, not the `z` fold commands and `HostHooks` seam
    // `crate::engine::handle_z_key`/`crate::operator::Op::Fold` implement
    // (those cases, and an operator or `Ctrl-D`/`H`/`L` crossing a closed
    // fold they create, all pass now).
    // ---------------------------------------------------------------
    (
        "fold",
        "fold:indent:foldlevel1 j skips the closed nested fold",
    ),
    ("fold", "fold:indent:zc recloses the level-1 fold"),
    (
        "fold",
        "fold:indent:default foldnestmax leaves the level-2 fold closed",
    ),
    ("fold", "fold:marker:set fdm=marker via :set"),
    (
        "fold",
        "fold:marker:foldlevel0 j crosses the whole outer fold",
    ),
    (
        "fold",
        "fold:marker:foldlevel1 j steps to the nested fold header",
    ),
    (
        "fold",
        "fold:marker:foldlevel1 j skips the closed nested fold",
    ),
    ("fold", "fold:marker:zM recloses after zR"),
    ("fold", "fold:marker:zc recloses the level-1 fold"),
    ("fold", "fold:marker:custom foldmarker pair"),
    ("fold", "fold:ex::fold creates and closes a manual fold"),
    (
        "fold",
        "fold:ex::foldclose! on a nested range closes every level",
    ),
    (
        "fold",
        "fold:ex::folddoopen only touches lines outside the closed fold",
    ),
    (
        "fold",
        "fold:ex::folddoclosed only touches lines inside the closed fold",
    ),
    // ---------------------------------------------------------------
    // `map`: key mapping (`:map`/`:nmap`/`:noremap`/`:inoremap`/
    // `:onoremap`, leader expansion, and `:nmap`'s own recursive-chase
    // depth guard) isn't implemented — `HostContext` has no map table, so
    // every key reaches `VimEngine` exactly as typed, never remapped or
    // chased through another mapping first.
    // ---------------------------------------------------------------
    ("map", "map:inoremap_jk_to_escape"),
    ("map", "map:nmap_chases_recursively"),
    ("map", "map:nnoremap_does_not_chase"),
    ("map", "map:recursive_cycle_hits_depth_guard"),
    ("map", "map:leader_expands_in_lhs"),
    ("map", "map:onoremap_extends_a_motion"),
    // ---------------------------------------------------------------
    // `misc`: a cross-section of smaller fixtures, each failing for its
    // own specific reason below.
    // ---------------------------------------------------------------

    // `&`/`g&` hand `s` / `%s//~/&` to the host as `Effect::ExCommand`,
    // and the host's ex layer runs the substitution
    // (`quadraui-editor`'s `keymap::repeat_substitute_tests` drives these
    // two fixtures through one); this reference host has no ex layer, so
    // neither the first `:s` nor the repeat edits the buffer.
    ("misc", "misc:& after &&"),
    ("misc", "misc:g& after range"),
    // `:`/`:s` themselves need an ex layer this reference host doesn't
    // have — same gap as every `ex`-area fixture above.
    ("misc", "misc:: with count"),
    ("misc", "misc:3:s"),
    ("misc", "misc:count then : then range"),
    ("misc", "misc:. after :normal"),
    ("misc", "misc:. after :g normal"),
    ("misc", "misc:dot after @: "),
    // Replace mode's `<BS>` keeps deleting past the point the Replace
    // session began, instead of stopping once every typed character has
    // been restored to its pre-session original (`:h i_Backspace` applies
    // to `R` mode's own `<BS>` the same as Insert's).
    ("misc", "misc:R at eol then BS"),
    // `gp` after a charwise Visual yank that crosses a partial final line
    // lands the cursor one column short of where Vim's own `gp` (cursor
    // immediately after the pasted text) puts it — a gap in `gp`'s own
    // cursor placement for a multi-line paste, not the text it pastes
    // (which already matches).
    ("misc", "misc:gp charwise multi"),
    // `gv` after a linewise Visual `p` (which replaces the selection
    // rather than extending past it) reselects the pre-paste
    // anchor/head instead of the region the paste actually left behind —
    // `gv`'s last-selection tracking doesn't update when a Visual-mode
    // put replaces what was selected.
    ("misc", "misc:gv after p"),
    // ---------------------------------------------------------------
    // `opt`.
    // ---------------------------------------------------------------

    // The `'backspace'` option (`eol`/`start`/`indent` sub-flags, `:h
    // 'backspace'`) isn't read by this crate at all — `HostContext` has no
    // field for it, so `<BS>` always behaves as the permissive
    // `indent,eol,start` regardless of what a fixture's `setup` sets.
    ("opt", "opt:backspace without eol keeps lines separate"),
    (
        "opt",
        "opt:backspace without start blocks BS after cursor moves off the typed line",
    ),
    // `'whichwrap'`'s `h`/`l`-wraps-to-the-adjacent-line rule is read only
    // by Normal-mode motion handling; Visual mode's own `<BS>` (a
    // cursor-left alias inside Visual, `:h v_<BS>`) moves the cursor
    // through a different path that doesn't consult it.
    (
        "opt",
        "opt:whichwrap Visual-mode <BS> wraps like Normal-mode h",
    ),
    // Section-end and comment/`#if` motions (`][`, `[]`, `]M`, `]*`, `]#`, …).
    ("word", "word:]["),
    ("word", "word:[]"),
    ("word", "word:]M next method end"),
    ("word", "word:[M previous method end"),
    ("word", "word:]* comment end"),
    ("word", "word:[* comment start"),
    ("word", "word:]/ comment end"),
    ("word", "word:[/ comment start"),
    ("word", "word:]# forward to matching #else/#endif"),
    ("word", "word:[# backward to matching #if/#else"),
    // `>>`, `:`-commands and `'virtualedit'` — not this issue's `d`/`y`.
    ("word", "word:virtualedit=all lets l pass $"),
    // A `:`-command embedded in `keys` (`:set ts=8 sts=2<CR>`, `:set
    // noet<CR>`, `:s/a/b/<CR>`) — this crate has no command-line mode
    // yet, so the `:set` that would turn on `'softtabstop'` for these two
    // never runs and `<Tab>`/`<BS>` round to `'tabstop'`/one character
    // instead, same gap as every other `:`-command fixture below.
    ("ins", "ins:Tab uses softtabstop not tabstop"),
    ("ins", "ins:BS over softtabstop removes a whole soft-tab"),
    ("ins", "ins:Tab at start (nosmarttab)"),
    ("ins", "ins:Tab mid line ts8"),
    ("ins", "ins:C-t noet"),
    ("ins", "ins:C-o :s"),
    // Completion (`Ctrl-N`/`Ctrl-P`/`Ctrl-X{sub}`) is forwarded to the host
    // as `Effect::HostCommand` and never touches the buffer itself — these
    // fixtures expect Neovim's own completion engine to have inserted text.
    ("ins", "ins:C-n completion"),
    ("ins", "ins:C-p completion"),
    ("ins", "ins:C-x C-l line completion"),
    ("ins", "ins:C-x C-f filename completion"),
    // `Ctrl-R{reg}` reinserts a register's content char by char through
    // `insert_char`, not through the same typed-key dispatch a literal
    // `Tab` goes through — so an embedded tab stays a tab instead of
    // expanding to spaces under `'expandtab'`.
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
    // (+ `x`/`X`/`D`/`Y`) and `p`/`P`/`gp`/`gP` — Ctrl-A/Ctrl-X and the
    // expression/command/search registers. Each is its own later issue
    // (#3493 `Ctrl-A`/`Ctrl-X`); none is `d`/`y`/`c`/`p`/`P` or a text
    // object itself.
    // ---------------------------------------------------------------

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
    // `":`/`"/` (last command-line / last search pattern) are valid,
    // read-only register names (naming either no longer cancels the `"`
    // prefix), but still read back empty: neither this crate's engine-side
    // `last_search_pattern` state (what `n`/`N` read) nor its `:` command
    // line's own history is wired into `RegisterStore` yet.
    ("reg", "reg:\": last cmd"),
    ("reg", "reg:\"/ last search"),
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
    // `gd` (jump to the identifier's local declaration, `:h gd`) — a
    // different primitive from `gn`/`gN` and the plain
    // `/`/`?`/`n`/`N`/`*`/`#`/`g*`/`g#` motions this issue covers; needs a
    // host-side notion of "declaration" this crate has none of.
    ("search", "search:gd"),
    // `:set nowrapscan<CR>` embedded in `keys` — same no-command-line gap
    // as `search:ic` above; the option never actually changes, so `gn`
    // runs against `ctx.wrapscan`'s own default (`true`) and wraps instead
    // of stopping with "no match" the way real Neovim's actually-applied
    // `nowrapscan` does.
    ("search", "search:gn respects nowrapscan"),
    // ---------------------------------------------------------------
    // `scroll`: scroll and screen motions (this issue's own area). Every
    // failure here falls into a gap this crate already deviates on
    // elsewhere in the corpus, or needs a feature outside this issue's
    // `Ctrl-D`/`Ctrl-U`/`Ctrl-F`/`Ctrl-B`/`Ctrl-E`/`Ctrl-Y`/`H`/`M`/`L`/
    // `zt`/`zz`/`zb` list.
    // ---------------------------------------------------------------

    // `'scrolloff'` — not a `HostContext` option this issue adds, and
    // `:set so=5` never runs anyway (no ex layer; see every `:`-embedded
    // `ins:C-o :s`-style fixture above).
    ("scroll", "scroll:so=5 30G H"),
    ("scroll", "scroll:so=5 C-e"),
    // ---------------------------------------------------------------
    // `undo`: `u`/`Ctrl-R`/`U` with counts (this issue's own area). Every
    // failure here either depends on a feature this crate doesn't have at
    // all (macros, dot-repeat, Visual mode, an ex layer) or sits past
    // what `` `[ ``/`` `] `` plus a host's own undo storage can restore.
    // ---------------------------------------------------------------

    // `undo:U` expects `[""]` for `xxxU` on `"abcdef"`, an exporter
    // artifact of `nvim_buf_set_lines`'s undofile interaction recorded by
    // vimcode's own Neovim-conformance harness (`tests/nvim_conformance.rs`)
    // rather than real Vim behavior: typing `xxxU` through a real,
    // interactive `nvim --headless` gives back `"abcdef"`, matching
    // `:h U`'s documented per-line restore, which is what this crate's own
    // `U` now does too — this fixture's own expectation is simply wrong,
    // not a gap on this crate's side.
    ("undo", "undo:U"),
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
    // ---------------------------------------------------------------
    // `dot`: `.` for every operator/motion/text-object/Insert command,
    // with counts (this issue's own area). Every failure here falls into
    // a gap this crate already deviates on elsewhere in the corpus, not a
    // new one.
    // ---------------------------------------------------------------

    // `&`/`g&` hand `s` / `%s//~/&` to the host as `Effect::ExCommand`,
    // and the host's ex layer runs the substitution
    // (`quadraui-editor`'s `keymap::repeat_substitute_tests` drives these
    // two fixtures through one); this reference host has no ex layer, so
    // the leading `:s` never substitutes and neither does the repeat.
    ("dot", "dot:& repeat sub"),
    ("dot", "dot:g&"),
    // `@:` re-runs the last `:` line, which this reference host has no ex
    // layer to run — same gap as every `ins:C-o :s`-style fixture above.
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
    Modifiers::CTRL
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
            "autoindent" => ctx.autoindent = parse_lua_bool(&value),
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
            "smarttab" => ctx.smarttab = parse_lua_bool(&value),
            "softtabstop" => assign_usize(&mut ctx.softtabstop, &value),
            "wrap" => ctx.wrap = parse_lua_bool(&value),
            // Not read by this crate's current grammar (cindent,
            // backspace, completeopt, fold*, hidden, magic, showmatch,
            // smartindent, …).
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
    // `Editor::run_keymap_effects`'s `commit_at_floor`: an `End` followed
    // by a group still open when the key returns (an arrow key's split)
    // closes and reopens the wrap's own level too, so the step before the
    // split commits on its own; every other `End` commits with the wrap.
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
            Effect::UndoGroupBegin => history.begin_group(buf.text()),
            Effect::UndoGroupEnd => {
                history.end_group(buf.text());
                if opens_after > 0 {
                    history.end_group(buf.text());
                    history.begin_group(buf.text());
                }
            }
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

/// The reference host's one `:set` option: `:set tw=N`/`:set textwidth=N`
/// (`Effect::ExCommand`) updates [`HostContext::textwidth`], the option
/// `gq`/`gw` read. Every other `:set` is left unapplied, so the
/// deviations listed for those options above stay honest.
fn apply_set_textwidth(ctx: &mut HostContext, effects: &[Effect]) {
    for effect in effects {
        let Effect::ExCommand(cmd) = effect else {
            continue;
        };
        let Some(args) = cmd.trim().strip_prefix("set ") else {
            continue;
        };
        for arg in args.split_whitespace() {
            if let Some((name, value)) = arg.split_once('=') {
                if matches!(name, "tw" | "textwidth") {
                    assign_usize(&mut ctx.textwidth, value);
                }
            }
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
/// unsupported key, or an `expect.mode` this crate's `Mode` can't name).
/// A minimal, in-memory fold store standing in for a real host's own
/// (`quadraui_editor::view::View::folds`/`fold_defs`, which this crate
/// doesn't depend on) — just enough of the same two-list shape to answer
/// [`HostHooks`]'s fold queries and carry out an [`Effect::Fold`] the
/// engine returns, so the corpus below can drive the fold `z` commands
/// end to end the same way a real host would.
#[derive(Debug, Default)]
struct FoldStore {
    /// Closed fold regions, `(start, end)`, lines `start+1..=end` hidden.
    folds: Vec<(usize, usize)>,
    /// Every fold region ever defined, open or closed.
    defs: Vec<(usize, usize)>,
}

impl FoldStore {
    fn apply(&mut self, action: FoldAction) {
        match action {
            FoldAction::Open { range, recursive } => {
                let (s, e) = (range.start.line, range.end.line);
                if recursive {
                    self.folds.retain(|&(fs, _)| !(fs >= s && fs <= e));
                } else {
                    self.folds.retain(|&(fs, _)| fs != s);
                }
            }
            FoldAction::Close { range } => {
                let (s, e) = (range.start.line, range.end.line);
                if !self.defs.contains(&(s, e)) {
                    self.defs.push((s, e));
                }
                if !self.folds.contains(&(s, e)) {
                    self.folds.push((s, e));
                }
            }
            FoldAction::Delete { range, recursive } => {
                let (s, e) = (range.start.line, range.end.line);
                if recursive {
                    self.folds.retain(|&(fs, _)| !(fs >= s && fs <= e));
                    self.defs.retain(|&(fs, _)| !(fs >= s && fs <= e));
                } else {
                    self.folds.retain(|&(fs, _)| fs != s);
                    self.defs.retain(|&(fs, _)| fs != s);
                }
            }
            FoldAction::OpenAll => self.folds.clear(),
            FoldAction::CloseAll => self.folds = self.defs.clone(),
            FoldAction::DeleteAll => {
                self.folds.clear();
                self.defs.clear();
            }
            // `FoldAction` is `#[non_exhaustive]`: an action this harness
            // doesn't yet know carries out as a no-op rather than failing
            // to build against a future variant.
            _ => {}
        }
    }
}

fn to_range(start: usize, end: usize) -> Range {
    Range::new(Pos::new(start, 0), Pos::new(end, 0))
}

/// [`HostHooks`] over a shared [`FoldStore`] — `Rc<RefCell<_>>` so the
/// harness below keeps its own handle to mutate the same store an
/// already-built [`HostContext::hooks`] reads from, the same way a real
/// host's own fold-store type would.
#[derive(Debug, Clone)]
struct FoldHost(Rc<RefCell<FoldStore>>);

impl HostHooks for FoldHost {
    fn fold_query(&self, pos: Pos) -> Option<Range> {
        self.0
            .borrow()
            .folds
            .iter()
            .filter(|&&(s, e)| s <= pos.line && pos.line <= e)
            .max_by_key(|&&(s, e)| e - s)
            .map(|&(s, e)| to_range(s, e))
    }

    fn fold_def_query(&self, pos: Pos) -> Option<Range> {
        self.0
            .borrow()
            .defs
            .iter()
            .filter(|&&(s, e)| s <= pos.line && pos.line <= e)
            .min_by_key(|&&(s, e)| e - s)
            .map(|&(s, e)| to_range(s, e))
    }

    fn fold_chain_at(&self, pos: Pos) -> Vec<Range> {
        self.0
            .borrow()
            .folds
            .iter()
            .filter(|&&(s, e)| s <= pos.line && pos.line <= e)
            .map(|&(s, e)| to_range(s, e))
            .collect()
    }

    fn fold_next_start(&self, line: usize) -> Option<usize> {
        self.0
            .borrow()
            .defs
            .iter()
            .map(|&(s, _)| s)
            .filter(|&s| s > line)
            .min()
    }

    fn fold_prev_end(&self, line: usize) -> Option<usize> {
        self.0
            .borrow()
            .defs
            .iter()
            .map(|&(_, e)| e)
            .filter(|&e| e < line)
            .max()
    }
}

/// Carries out every [`Effect::Fold`] in `effects` against `store` —
/// [`FoldHost`]'s write side, called right after a key returns, same as a
/// real host's own effect-application loop.
fn apply_fold_effects(store: &Rc<RefCell<FoldStore>>, effects: &[Effect]) {
    for effect in effects {
        if let Effect::Fold(action) = effect {
            store.borrow_mut().apply(*action);
        }
    }
}

fn run_fixture(fixture: &Fixture) -> Result<(), String> {
    let keys = parse_keys(&fixture.keys).ok_or("unsupported key notation in `keys`")?;
    let mut ctx = host_context_from_setup(&fixture.setup);
    let fold_store = Rc::new(RefCell::new(FoldStore::default()));
    ctx.hooks = Some(Rc::new(FoldHost(fold_store.clone())));
    let mut buf = VecBuffer::from_text(&fixture.lines.join("\n"));
    let selections = build_selections(&fixture.selections);
    let mode = initial_mode(&selections);
    let mut engine = VimEngine::from_state(mode, selections);
    let mut history = UndoHistory::default();
    for (key, mods) in keys {
        let remaining =
            drive_key_through_history(&mut engine, &mut buf, &ctx, &mut history, key, mods);
        apply_set_textwidth(&mut ctx, &remaining);
        apply_fold_effects(&fold_store, &remaining);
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

    for (name, spec) in &fixture.expect.regs {
        let mut chars = name.chars();
        let (Some(reg_name), None) = (chars.next(), chars.next()) else {
            return Err(format!(
                "expect.regs: register name {name:?} isn't a single character"
            ));
        };
        let want_linewise = match spec.kind.as_str() {
            "linewise" => true,
            // `VimEngine::register` doesn't expose the blockwise flag
            // ([`register::EngineRegisters`] tracks it internally but has
            // no public getter), so a `"blockwise"` expectation is checked
            // the same as `"charwise"` — text and non-linewise — without
            // confirming the put-shape itself.
            "charwise" | "blockwise" => false,
            other => return Err(format!("expect.regs[{name:?}]: unknown type {other:?}")),
        };
        match engine.register(reg_name) {
            Some((text, linewise)) if text == spec.text && linewise == want_linewise => {}
            Some((text, linewise)) => {
                return Err(format!(
                    "register {name:?}: got ({text:?}, linewise={linewise}), want ({:?}, type={:?})",
                    spec.text, spec.kind
                ));
            }
            None => {
                return Err(format!(
                    "register {name:?}: not set, want ({:?}, type={:?})",
                    spec.text, spec.kind
                ));
            }
        }
    }

    if let Some(want_top) = fixture.expect.scroll_top {
        let got_top = engine.scroll_top();
        if got_top != want_top {
            return Err(format!("scroll_top: got {got_top}, want {want_top}"));
        }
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
        let mut passed = 0usize;
        let mut deviations_here = 0usize;

        for fixture in &cases {
            let label = fixture.label.as_str();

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
            if deviations_here > 0 {
                format!(" ({deviations_here} known deviation(s))")
            } else {
                String::new()
            }
        );
    }
    print!("{summary}");

    for &(area, label) in KNOWN_DEVIATIONS {
        if !seen_deviations.contains(&(area, label.to_string())) {
            problems.push(format!(
                "KNOWN_DEVIATIONS names '{label}' in area '{area}', but no such case was found in the vendored corpus"
            ));
        }
    }

    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

// ---------------------------------------------------------------------
// `fuzz.toml`: this crate's own differential-fuzz regression corpus, not
// part of `AREAS` (see `corpus/README.md` — adding it there would make
// `drift::vendored_corpus_matches_manifest` treat it as vendored, which it
// isn't). Same bidirectional pass/known-deviation gate as
// `vim_corpus_conformance`, with its own small deviation list instead of
// sharing `KNOWN_DEVIATIONS`.
// ---------------------------------------------------------------------

/// Every `fuzz.toml` case that doesn't match its recorded Neovim `expect`,
/// by label, with the reason. Bidirectional like `KNOWN_DEVIATIONS`: a
/// listed label that starts passing, or that no longer exists in
/// `fuzz.toml`, fails the test.
const FUZZ_KNOWN_DEVIATIONS: &[&str] = &[
    // `ciw` on a line that is both empty and the buffer's physical last
    // line: real Neovim falls back across that line's own leading newline
    // (no distinction there between "ends with a newline" and "last line
    // is empty"), which this crate's `ciw` doesn't reproduce — matches
    // `tools/vimfuzz/nvim_compare.py`'s `is_known_deviation`
    // (`_IW_IN_EMPTY_LAST_LINE`: keys is `[dcy]iw`, cursor at col 0 on the
    // buffer's last line, and that line is empty).
    "vimfuzz:seed4:237 ciw",
];

#[test]
fn fuzz_corpus_conformance() {
    let toml_src = include_str!("corpus/fuzz.toml");
    let cases: Vec<Fixture> = toml::from_str::<CorpusFile>(toml_src)
        .expect("corpus/fuzz.toml must parse as a CorpusFile")
        .cases;

    let mut problems = Vec::new();
    let mut seen_deviations: HashSet<&str> = HashSet::new();
    let mut passed = 0usize;
    let mut deviations = 0usize;
    let total = cases.len();

    for fixture in &cases {
        let label = fixture.label.as_str();
        let result = run_fixture(fixture);
        let is_known_deviation = FUZZ_KNOWN_DEVIATIONS.contains(&label);
        if is_known_deviation {
            seen_deviations.insert(label);
        }

        match classify(result, is_known_deviation) {
            Outcome::Pass => passed += 1,
            Outcome::StaleDeviation => {
                problems.push(format!(
                    "fuzz: '{label}' is listed in FUZZ_KNOWN_DEVIATIONS but now passes — remove it"
                ));
            }
            Outcome::ExpectedDeviation => deviations += 1,
            Outcome::Regression(reason) => {
                problems.push(format!(
                    "fuzz: '{label}' failed and is not a known deviation: {reason}"
                ));
            }
        }
    }

    println!(
        "FUZZ {passed}/{total}{}",
        if deviations > 0 {
            format!(" ({deviations} known deviation(s))")
        } else {
            String::new()
        }
    );

    for &label in FUZZ_KNOWN_DEVIATIONS {
        if !seen_deviations.contains(label) {
            problems.push(format!(
                "FUZZ_KNOWN_DEVIATIONS names '{label}', but no such case was found in corpus/fuzz.toml"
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
// README drift: `tools/gen_vim_feature_table.py` writes a per-area
// "Pass rate" table (`pass = total cases - KNOWN_DEVIATIONS`) into every
// editor-layer crate's README, between a pair of sentinel HTML comments.
// This mirrors `quadraui/tests/readme_truth.rs`'s own approach (derive
// ground truth from the crate itself, fail if a doc stops agreeing with
// it) rather than re-running the python script from a Rust test.
// ---------------------------------------------------------------------

mod readme_drift {
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::PathBuf;

    use super::{CorpusFile, AREAS, KNOWN_DEVIATIONS};

    const BEGIN_MARKER: &str = "<!-- BEGIN GENERATED: tools/gen_vim_feature_table.py -->";
    const END_MARKER: &str = "<!-- END GENERATED: tools/gen_vim_feature_table.py -->";

    /// Every README `tools/gen_vim_feature_table.py` writes the generated
    /// table into, relative to the repo root (this crate's
    /// `CARGO_MANIFEST_DIR`'s own parent).
    const TARGET_READMES: &[&str] = &[
        "quadraui-vim/README.md",
        "quadraui-text/README.md",
        "quadraui-edit/README.md",
        "quadraui-editor/README.md",
        "quadraui-syntax/README.md",
    ];

    fn repo_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("quadraui-vim crate dir always has a parent (the repo root)")
            .to_path_buf()
    }

    /// `{area: total case count}`, parsed the same way [`vim_corpus_conformance`]
    /// parses `AREAS` — the vendored TOML is the ground truth for "how many
    /// cases exist", not a count anything should hand-maintain.
    fn area_totals() -> BTreeMap<&'static str, usize> {
        AREAS
            .iter()
            .map(|&(area, toml_src)| {
                let cases = toml::from_str::<CorpusFile>(toml_src)
                    .expect("vendored corpus file must parse")
                    .cases;
                (area, cases.len())
            })
            .collect()
    }

    /// `{area: known-deviation count}` from [`KNOWN_DEVIATIONS`]. An area
    /// with zero entries (`num`, `vb` today) is simply absent.
    fn known_deviation_counts() -> BTreeMap<&'static str, usize> {
        let mut counts = BTreeMap::new();
        for &(area, _label) in KNOWN_DEVIATIONS {
            *counts.entry(area).or_insert(0) += 1;
        }
        counts
    }

    /// `pass = total - known_deviations` per area — the exact number
    /// `vim_corpus_conformance`'s own per-area summary line prints, as
    /// long as that test is green (no `Regression`/`StaleDeviation`).
    fn expected_pass_rates() -> BTreeMap<&'static str, (usize, usize)> {
        let totals = area_totals();
        let deviations = known_deviation_counts();
        totals
            .into_iter()
            .map(|(area, total)| {
                let dev = deviations.get(area).copied().unwrap_or(0);
                (area, (total.saturating_sub(dev), total))
            })
            .collect()
    }

    #[test]
    fn every_editor_crate_readme_has_the_generated_table_markers() {
        for rel in TARGET_READMES {
            let path = repo_root().join(rel);
            let text = fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
            assert!(
                text.contains(BEGIN_MARKER) && text.contains(END_MARKER),
                "{rel} is missing the generated-table markers ({BEGIN_MARKER:?} / \
                 {END_MARKER:?}) that `tools/gen_vim_feature_table.py` writes \
                 between — add them once by hand (see the other editor-layer \
                 crates' READMEs for the shape), then run \
                 `tools/gen_vim_feature_table.py` to fill the table in."
            );
        }
    }

    /// Pulls `{AREA_UPPER: pass-rate cell}` out of a generated table block,
    /// one entry per `| **AREA_UPPER...** | N/M | ... | ... |` row, so a
    /// caller can compare a specific area's own number instead of asking
    /// "does this number appear anywhere in the block" — which an unrelated
    /// area's identical or substring-matching rate would also satisfy.
    ///
    /// Returns `Err` naming any label that appears more than once, since a
    /// duplicate row means later lookups would silently see only the last
    /// one.
    fn parse_table_rows(block: &str) -> Result<BTreeMap<String, String>, String> {
        let mut rows = BTreeMap::new();
        for line in block.lines() {
            let line = line.trim();
            let Some(after_bold) = line.strip_prefix("| **") else {
                continue;
            };
            // The label is the run of uppercase ASCII letters/underscores
            // right after the opening `**` — e.g. `INS` out of
            // `INS (Insert/Replace mode — …)**`, or `VB` out of `VB**`.
            let label_len = after_bold
                .find(|c: char| !(c.is_ascii_uppercase() || c == '_'))
                .unwrap_or(after_bold.len());
            let label = &after_bold[..label_len];
            if label.is_empty() {
                continue;
            }
            let Some(rate) = line.split('|').nth(2) else {
                continue;
            };
            if rows
                .insert(label.to_string(), rate.trim().to_string())
                .is_some()
            {
                return Err(format!(
                    "label '{label}' appears more than once in the generated table"
                ));
            }
        }
        Ok(rows)
    }

    #[test]
    fn every_editor_crate_readmes_pass_rates_match_the_corpus() {
        let expected = expected_pass_rates();
        let mut problems = Vec::new();

        for rel in TARGET_READMES {
            let path = repo_root().join(rel);
            let text = fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
            let Some(start) = text.find(BEGIN_MARKER) else {
                // Covered by `every_editor_crate_readme_has_the_generated_table_markers`.
                continue;
            };
            let Some(end) = text.find(END_MARKER) else {
                continue;
            };
            let block = &text[start..end];

            let rows = match parse_table_rows(block) {
                Ok(rows) => rows,
                Err(e) => {
                    problems.push(format!("{rel}: {e}"));
                    continue;
                }
            };

            for (&area, &(pass, total)) in &expected {
                let label = area.to_uppercase();
                let expected_rate = format!("{pass}/{total}");
                match rows.get(&label) {
                    None => problems.push(format!(
                        "{rel}: generated table has no row for area '{area}' \
                         (expected a `| **{label}` row) — rerun \
                         `tools/gen_vim_feature_table.py` to regenerate every \
                         editor-layer crate's README."
                    )),
                    Some(actual_rate) if actual_rate != &expected_rate => {
                        problems.push(format!(
                            "{rel}: area '{area}'s row shows \"{actual_rate}\" but should \
                             be \"{expected_rate}\" ({pass} passing of {total} total cases, \
                             from tests/corpus/{area}.toml and KNOWN_DEVIATIONS in this \
                             file) — rerun `tools/gen_vim_feature_table.py` to regenerate \
                             every editor-layer crate's README."
                        ));
                    }
                    Some(_) => {}
                }
            }

            // Every row in the table belongs to a known area — catches a
            // stray or misspelled label that `expected`'s lookup above
            // would otherwise never notice.
            for label in rows.keys() {
                if !expected.keys().any(|area| area.to_uppercase() == *label) {
                    problems.push(format!(
                        "{rel}: generated table has a row for unknown area '{label}' \
                         (not one of {:?})",
                        expected.keys().collect::<Vec<_>>()
                    ));
                }
            }
        }

        assert!(problems.is_empty(), "{}", problems.join("\n"));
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
                regs: BTreeMap::new(),
                scroll_top: None,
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
    fn a_case_matching_vim_engine_and_unlisted_is_a_plain_pass() {
        // A fixture that already matches `VimEngine`'s behaviour, and
        // isn't listed in `KNOWN_DEVIATIONS`, must classify as a plain
        // pass and never fail the suite.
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

// ---------------------------------------------------------------------
// `expect.regs`/`expect.scroll_top`: no vendored fixture names either
// field today, so these pin the assertion itself against synthetic
// fixtures rather than a real corpus case.
// ---------------------------------------------------------------------

#[cfg(test)]
mod regs_and_scroll_top_tests {
    use super::*;

    fn yank_fixture() -> Fixture {
        // `yl` on "ab" from col 0 yanks "a" charwise into both the
        // unnamed (`"`) and yank (`0`) registers, cursor unmoved.
        Fixture {
            label: "gate:yl yanks into unnamed and yank registers".to_string(),
            lines: vec!["ab".to_string()],
            keys: "yl".to_string(),
            setup: String::new(),
            selections: vec![SelectionSpec {
                anchor: PosSpec { line: 0, col: 0 },
                head: PosSpec { line: 0, col: 0 },
            }],
            expect: Expect {
                lines: vec!["ab".to_string()],
                selections: vec![SelectionSpec {
                    anchor: PosSpec { line: 0, col: 0 },
                    head: PosSpec { line: 0, col: 0 },
                }],
                mode: "normal".to_string(),
                regs: BTreeMap::new(),
                scroll_top: None,
                effects: None,
            },
        }
    }

    #[test]
    fn a_register_matching_the_engines_store_passes() {
        let mut fixture = yank_fixture();
        fixture.expect.regs.insert(
            "\"".to_string(),
            RegSpec {
                text: "a".to_string(),
                kind: "charwise".to_string(),
            },
        );
        fixture.expect.regs.insert(
            "0".to_string(),
            RegSpec {
                text: "a".to_string(),
                kind: "charwise".to_string(),
            },
        );
        assert_eq!(run_fixture(&fixture), Ok(()));
    }

    #[test]
    fn a_register_with_the_wrong_text_fails() {
        let mut fixture = yank_fixture();
        fixture.expect.regs.insert(
            "\"".to_string(),
            RegSpec {
                text: "z".to_string(),
                kind: "charwise".to_string(),
            },
        );
        let err = run_fixture(&fixture).unwrap_err();
        assert!(err.contains("register"), "{err}");
    }

    #[test]
    fn a_register_with_the_wrong_shape_fails() {
        let mut fixture = yank_fixture();
        fixture.expect.regs.insert(
            "\"".to_string(),
            RegSpec {
                text: "a".to_string(),
                kind: "linewise".to_string(),
            },
        );
        let err = run_fixture(&fixture).unwrap_err();
        assert!(err.contains("register"), "{err}");
    }

    #[test]
    fn an_unset_register_fails() {
        let mut fixture = yank_fixture();
        fixture.expect.regs.insert(
            "a".to_string(),
            RegSpec {
                text: "a".to_string(),
                kind: "charwise".to_string(),
            },
        );
        let err = run_fixture(&fixture).unwrap_err();
        assert!(err.contains("not set"), "{err}");
    }

    fn zt_fixture(scroll_top: Option<usize>) -> Fixture {
        // `zt` on a 5-line buffer with the cursor on line 3 lands
        // `scroll_top` exactly on the cursor's own line
        // (`crate::scroll::scroll_cursor_top`).
        let lines: Vec<String> = (0..5).map(|n| format!("line{n}")).collect();
        Fixture {
            label: "gate:zt lands scroll_top on the cursor's line".to_string(),
            lines,
            keys: "zt".to_string(),
            setup: String::new(),
            selections: vec![SelectionSpec {
                anchor: PosSpec { line: 3, col: 0 },
                head: PosSpec { line: 3, col: 0 },
            }],
            expect: Expect {
                lines: (0..5).map(|n| format!("line{n}")).collect(),
                selections: vec![SelectionSpec {
                    anchor: PosSpec { line: 3, col: 0 },
                    head: PosSpec { line: 3, col: 0 },
                }],
                mode: "normal".to_string(),
                regs: BTreeMap::new(),
                scroll_top,
                effects: None,
            },
        }
    }

    #[test]
    fn a_matching_scroll_top_passes() {
        assert_eq!(run_fixture(&zt_fixture(Some(3))), Ok(()));
    }

    #[test]
    fn a_mismatched_scroll_top_fails() {
        let err = run_fixture(&zt_fixture(Some(0))).unwrap_err();
        assert!(err.contains("scroll_top"), "{err}");
    }

    #[test]
    fn no_scroll_top_expectation_asserts_nothing() {
        assert_eq!(run_fixture(&zt_fixture(None)), Ok(()));
    }
}

// ---------------------------------------------------------------------
// `VimEngine`'s own undo-cursor stack: `u`/`U` must land back on the
// specific change being undone, kept in step with the host's own undo
// history (`quadraui_vim::engine`'s `undo_cursor_stack` doc comment) —
// neither fixture here comes from the vendored corpus, so they pin the
// behaviour directly the way `gate_tests`/`regs_and_scroll_top_tests` do.
// ---------------------------------------------------------------------

#[cfg(test)]
mod undo_cursor_stack_tests {
    use super::*;

    fn run_keys(
        engine: &mut VimEngine,
        buf: &mut VecBuffer,
        ctx: &HostContext,
        history: &mut UndoHistory,
        keys: &str,
    ) {
        for (key, mods) in parse_keys(keys).expect("valid key notation") {
            let remaining = drive_key_through_history(engine, buf, ctx, history, key, mods);
            apply_undo_redo_effects(engine, buf, history, remaining);
        }
    }

    #[test]
    fn a_no_op_shift_between_two_real_edits_does_not_shift_undos_cursor() {
        // `<<` on an unindented line still opens and closes its own
        // `UndoGroupBegin`/`End` even though nothing changes
        // (`operator_shift_join::shift_lines` always emits the pair), and
        // `Document::commit_group` drops a group whose `before == after`
        // — the engine's own undo-cursor stack must skip it too, or
        // `dd`'s own `u` lands on the no-op's position instead of `dd`'s.
        let ctx = HostContext::default();
        let mut buf = VecBuffer::from_text("zero\none\ntwotwotwo");
        let start = Pos::new(2, 5);
        let mut engine = VimEngine::from_state(
            Mode::Normal,
            Selections::single(Selection::new(start, start)),
        );
        let mut history = UndoHistory::default();

        run_keys(&mut engine, &mut buf, &ctx, &mut history, "ddgg<<");
        assert_eq!(buf.text(), "zero\none");

        run_keys(&mut engine, &mut buf, &ctx, &mut history, "u");
        assert_eq!(buf.text(), "zero\none\ntwotwotwo");
        assert_eq!(
            engine.selections().primary().head,
            start,
            "`u` restores `dd`'s own cursor, not the no-op `<<`'s"
        );
    }

    #[test]
    fn an_arrow_key_splits_an_insert_session_into_two_undo_steps() {
        // `insert::break_session`'s `End`+`Begin` commits the typing so far
        // as its own step; the undo-cursor stack records one entry per step
        // so a later `dd`'s `u`/`u`/`u` each land on their own change.
        let ctx = HostContext::default();
        let mut buf = VecBuffer::from_text("xyz\nsecond");
        let session_start = Pos::new(0, 1);
        let mut engine = VimEngine::from_state(
            Mode::Normal,
            Selections::single(Selection::new(session_start, session_start)),
        );
        let mut history = UndoHistory::default();

        run_keys(
            &mut engine,
            &mut buf,
            &ctx,
            &mut history,
            "ipq<Left>rs<Esc>",
        );
        assert_eq!(buf.text(), "xprsqyz\nsecond");

        run_keys(&mut engine, &mut buf, &ctx, &mut history, "dd");
        assert_eq!(buf.text(), "second");

        run_keys(&mut engine, &mut buf, &ctx, &mut history, "u");
        assert_eq!(buf.text(), "xprsqyz\nsecond", "first `u` undoes `dd` alone");

        run_keys(&mut engine, &mut buf, &ctx, &mut history, "u");
        assert_eq!(
            buf.text(),
            "xpqyz\nsecond",
            "second `u` undoes only the typing after the arrow key"
        );
        assert_eq!(
            engine.selections().primary().head,
            Pos::new(0, 2),
            "lands on the arrow key's split point"
        );

        run_keys(&mut engine, &mut buf, &ctx, &mut history, "u");
        assert_eq!(
            buf.text(),
            "xyz\nsecond",
            "third `u` undoes the typing before it"
        );
        assert_eq!(engine.selections().primary().head, session_start);
    }

    #[test]
    fn a_block_insert_and_its_replay_undo_as_one_step() {
        // `<Esc>` closes the first row's session and replays onto the other
        // rows as its own `Begin`/`End` pair within the same key: one host
        // step, one undo-cursor entry.
        let ctx = HostContext::default();
        let mut buf = VecBuffer::from_text("a\na\na\nend");
        let start = Pos::new(3, 2);
        let mut engine = VimEngine::from_state(
            Mode::Normal,
            Selections::single(Selection::new(start, start)),
        );
        let mut history = UndoHistory::default();

        run_keys(
            &mut engine,
            &mut buf,
            &ctx,
            &mut history,
            "xgg<C-v>jjIfoo<Esc>",
        );
        assert_eq!(buf.text(), "fooa\nfooa\nfooa\nen");

        run_keys(&mut engine, &mut buf, &ctx, &mut history, "u");
        assert_eq!(buf.text(), "a\na\na\nen", "one `u` undoes every row");
        assert_eq!(engine.selections().primary().head, Pos::new(0, 0));

        run_keys(&mut engine, &mut buf, &ctx, &mut history, "u");
        assert_eq!(buf.text(), "a\na\na\nend", "the next `u` reaches `x`");
        assert_eq!(engine.selections().primary().head, start);
    }

    #[test]
    fn a_macro_replaying_several_changes_undoes_as_one_step() {
        // The host commits a whole `@{reg}` replay as one undo step, so the
        // replay gets one undo-cursor entry, not one per replayed change:
        // otherwise every `u` after it lands one change off.
        let ctx = HostContext::default();
        let mut buf = VecBuffer::from_text("abc\ndef\nghi");
        let start = Pos::new(0, 0);
        let mut engine = VimEngine::from_state(
            Mode::Normal,
            Selections::single(Selection::new(start, start)),
        );
        let mut history = UndoHistory::default();

        run_keys(&mut engine, &mut buf, &ctx, &mut history, "qaxjxq");
        assert_eq!(buf.text(), "bc\nef\nghi");
        run_keys(&mut engine, &mut buf, &ctx, &mut history, "@a");
        assert_eq!(buf.text(), "bc\nf\nhi");

        run_keys(&mut engine, &mut buf, &ctx, &mut history, "u");
        assert_eq!(buf.text(), "bc\nef\nghi", "one `u` undoes the whole macro");
        assert_eq!(
            engine.selections().primary().head,
            Pos::new(1, 0),
            "lands where the macro's first change started"
        );

        run_keys(&mut engine, &mut buf, &ctx, &mut history, "u");
        assert_eq!(buf.text(), "bc\ndef\nghi");
        assert_eq!(engine.selections().primary().head, Pos::new(1, 0));

        run_keys(&mut engine, &mut buf, &ctx, &mut history, "u");
        assert_eq!(buf.text(), "abc\ndef\nghi");
        assert_eq!(engine.selections().primary().head, start);
    }

    #[test]
    fn dot_repeating_an_arrow_split_insert_undoes_as_one_step() {
        // The typed session is two host steps (the arrow key splits it), but
        // `.` replays it inside one host step, so it gets one entry.
        let ctx = HostContext::default();
        let mut buf = VecBuffer::from_text("xyz\nsecond");
        let start = Pos::new(0, 0);
        let mut engine = VimEngine::from_state(
            Mode::Normal,
            Selections::single(Selection::new(start, start)),
        );
        let mut history = UndoHistory::default();

        run_keys(
            &mut engine,
            &mut buf,
            &ctx,
            &mut history,
            "ifoo<Left>bar<Esc>",
        );
        assert_eq!(buf.text(), "fobaroxyz\nsecond");
        run_keys(&mut engine, &mut buf, &ctx, &mut history, "j0.");
        assert_eq!(buf.text(), "fobaroxyz\nfobarosecond");

        run_keys(&mut engine, &mut buf, &ctx, &mut history, "u");
        assert_eq!(buf.text(), "fobaroxyz\nsecond", "one `u` undoes the `.`");
        assert_eq!(engine.selections().primary().head, Pos::new(1, 0));

        run_keys(&mut engine, &mut buf, &ctx, &mut history, "u");
        assert_eq!(buf.text(), "fooxyz\nsecond");
        assert_eq!(engine.selections().primary().head, Pos::new(0, 2));

        run_keys(&mut engine, &mut buf, &ctx, &mut history, "u");
        assert_eq!(buf.text(), "xyz\nsecond");
        assert_eq!(engine.selections().primary().head, start);
    }

    #[test]
    fn an_unedited_insert_step_leaves_no_undo_cursor_entry() {
        // `i<Left>` closes a step that typed nothing, and `i<Esc>` opens and
        // closes one: the host commits neither, so neither may leave an
        // entry for an older `u` to pop by mistake.
        let ctx = HostContext::default();
        let mut buf = VecBuffer::from_text("xyz\nsecond");
        let start = Pos::new(1, 3);
        let mut engine = VimEngine::from_state(
            Mode::Normal,
            Selections::single(Selection::new(start, start)),
        );
        let mut history = UndoHistory::default();

        run_keys(&mut engine, &mut buf, &ctx, &mut history, "xggll");
        assert_eq!(buf.text(), "xyz\nsecnd");
        run_keys(
            &mut engine,
            &mut buf,
            &ctx,
            &mut history,
            "i<Esc>i<Left>b<Esc>",
        );
        assert_eq!(buf.text(), "bxyz\nsecnd");

        run_keys(&mut engine, &mut buf, &ctx, &mut history, "u");
        assert_eq!(buf.text(), "xyz\nsecnd");
        assert_eq!(engine.selections().primary().head, Pos::new(0, 0));

        run_keys(&mut engine, &mut buf, &ctx, &mut history, "u");
        assert_eq!(buf.text(), "xyz\nsecond", "`u` reaches `x`'s own change");
        assert_eq!(engine.selections().primary().head, start);
    }
}

// ---------------------------------------------------------------------
// `:h o_v` forcing over every motion the motion table resolves, `d<C-v>`
// leaving `gv` alone, and Visual-mode `gn` — hand-written cases with no
// vendored-corpus counterpart, each run through the same `run_fixture`
// the corpus uses.
// ---------------------------------------------------------------------

#[cfg(test)]
mod forced_motion_tests {
    use super::*;

    fn pos(line: usize, col: usize) -> PosSpec {
        PosSpec { line, col }
    }

    fn check(
        lines: &[&str],
        start: (usize, usize),
        keys: &str,
        want_lines: &[&str],
        mode: &str,
        want_sel: ((usize, usize), (usize, usize)),
    ) {
        let fixture = Fixture {
            label: format!("forced:{keys}"),
            lines: lines.iter().map(|l| l.to_string()).collect(),
            keys: keys.to_string(),
            setup: String::new(),
            selections: vec![SelectionSpec {
                anchor: pos(start.0, start.1),
                head: pos(start.0, start.1),
            }],
            expect: Expect {
                lines: want_lines.iter().map(|l| l.to_string()).collect(),
                selections: vec![SelectionSpec {
                    anchor: pos(want_sel.0 .0, want_sel.0 .1),
                    head: pos(want_sel.1 .0, want_sel.1 .1),
                }],
                mode: mode.to_string(),
                regs: BTreeMap::new(),
                scroll_top: None,
                effects: None,
            },
        };
        assert_eq!(run_fixture(&fixture), Ok(()), "keys {keys:?}");
    }

    fn normal(
        lines: &[&str],
        start: (usize, usize),
        keys: &str,
        want_lines: &[&str],
        cursor: (usize, usize),
    ) {
        check(lines, start, keys, want_lines, "normal", (cursor, cursor));
    }

    #[test]
    fn dv_capital_g_deletes_charwise_exclusive_to_the_landing() {
        normal(&["abcd", "efgh", " ijk"], (0, 1), "dvG", &["aijk"], (0, 1));
    }

    #[test]
    fn dv_close_brace_is_inclusive_of_the_blank_line() {
        normal(
            &["abc", "def", "", "ghi"],
            (0, 1),
            "dv}",
            &["a", "ghi"],
            (0, 0),
        );
    }

    #[test]
    fn dv_open_brace_includes_the_cursor_character() {
        normal(
            &["abc", "", "def", "ghi"],
            (3, 1),
            "dv{",
            &["abc", "i"],
            (1, 0),
        );
    }

    #[test]
    fn d_capital_v_find_deletes_the_whole_line() {
        // A linewise delete keeps the display column (`'nostartofline'`).
        normal(&["abc def", "ghi"], (0, 1), "dVfd", &["ghi"], (0, 1));
    }

    #[test]
    fn dv_percent_is_exclusive_of_the_matching_bracket() {
        normal(&["(ab) x"], (0, 0), "dv%", &[") x"], (0, 0));
    }

    #[test]
    fn dvn_is_inclusive_of_the_match_start() {
        normal(
            &["a foo b foo"],
            (0, 0),
            "/foo<CR>0dvn",
            &["oo b foo"],
            (0, 0),
        );
    }

    #[test]
    fn dv_apostrophe_mark_is_charwise_to_the_marks_first_non_blank() {
        normal(
            &["abc", "  def", "ghi"],
            (0, 1),
            "jmakdv'a",
            &["adef", "ghi"],
            (0, 1),
        );
    }

    #[test]
    fn dv_search_is_inclusive_of_the_match_start() {
        normal(&["a foo b"], (0, 0), "dv/foo<CR>", &["oo b"], (0, 0));
    }

    #[test]
    fn operator_over_n_sets_the_pcmark_at_the_motions_own_start() {
        // `/foo<CR>` already sets `''` to (0, 0); `j` then moves the cursor
        // without touching it. `yn`'s own jump (line 2 to line 3) must
        // overwrite `''` to line 2 — where `yn` started — not leave it at
        // the stale (0, 0) from the search (`:h jumplist`, `nv_next`).
        normal(
            &["foo", "foo", "foo", "foo"],
            (0, 0),
            "/foo<CR>jyn''",
            &["foo", "foo", "foo", "foo"],
            (2, 0),
        );
    }

    #[test]
    fn d_ctrl_v_j_leaves_gv_on_the_last_real_selection() {
        check(
            &["abcd", "efgh", "ijkl"],
            (2, 0),
            "vl<Esc>gg0ld<C-v>jgv",
            &["acd", "egh", "ijkl"],
            "visual",
            ((2, 0), (2, 1)),
        );
    }

    #[test]
    fn d_ctrl_v_j_with_no_earlier_selection_leaves_gv_with_nothing() {
        normal(
            &["abcd", "efgh", "ijkl"],
            (0, 1),
            "d<C-v>jgv",
            &["acd", "egh", "ijkl"],
            (0, 1),
        );
    }

    #[test]
    fn visual_gn_extends_the_selection_to_the_end_of_the_next_match() {
        check(
            &["xx foo bar foo"],
            (0, 0),
            "/foo<CR>0vgn",
            &["xx foo bar foo"],
            "visual",
            ((0, 0), (0, 5)),
        );
    }

    #[test]
    fn visual_gn_then_d_deletes_through_the_match() {
        normal(
            &["xx foo bar foo"],
            (0, 0),
            "/foo<CR>0vgnd",
            &[" bar foo"],
            (0, 0),
        );
    }
}
