# Changelog

All notable changes to `quadraui-vim` are documented in this file. The
format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

This file starts now, not retroactively -- `quadraui-vim` has history
predating it (see `git log -- quadraui-vim`); none of it is backfilled
here. `[Unreleased]` is where changelog discipline begins for this crate.

Unlike the `quadraui` Rust crate's own `CHANGELOG.md`, entries here are
written directly under `[Unreleased]` -- there is no `changelog.d/`
fragment step for this crate (that mechanism, and
`tools/changelog_check.py`'s enforcement of it, only covers
`quadraui/src/**`). This crate versions independently of `quadraui`'s own
release cadence, by ordinary semver as its own API changes; see its
`Cargo.toml` for the shared editor-layer publishing/MSRV policy decided
once across `quadraui-text`, `quadraui-edit`, `quadraui-vim`,
`quadraui-syntax` and `quadraui-editor`.

## [Unreleased]

### Migrating from 0.1 to 0.2

0.2.0 is the editor-layer crates' one breaking batch: `quadraui-text`,
`quadraui-vim`, `quadraui-edit`, `quadraui-editor` and `quadraui-syntax`
all move to 0.2.0 together and require each other at 0.2.0, so bump every
one you depend on at once (#4048).

- **`HostContext::fold_query`, `HostContext::abbrev_lookup` and the
  `FoldQuery` type alias are removed.** They were deprecated in 0.1.4 in
  favour of `HostContext::hooks`. Implement `HostHooks::fold_query` /
  `HostHooks::abbrev_lookup` on your hooks type and set
  `ctx.hooks = Some(Rc::new(my_hooks))`; a trait object can capture the
  host's own fold or abbreviation state, which a bare `fn` pointer cannot.
- **`HostContext::autoindent` is now `bool`** (Vim's `'autoindent'` option,
  on by default), not `Option<fn(&str) -> String>`. `Some(f)` → `true` plus
  a `HostHooks::autoindent` override that calls `f`; `None` → `false`.
  While the option is off, neither the hook nor `default_autoindent` is
  consulted. `HostHooks::autoindent` returning `None` still starts the new
  line unindented while the option is on.
- `HostContext` stays `#[non_exhaustive]`; build it from
  `HostContext::default()` and assign fields, as before.
- Key-modifier values now come from `quadraui-text` 0.2's `Modifiers`
  constants/builders (`Modifiers::CTRL`, …); see that crate's migration
  note.

### Added

- `shift_lines_buffer`: shift a line range by `'shiftwidth'` on any
  buffer, the same logic `>>`/`<<` use, for hosts implementing `:>`/`:<`.
- Section, unmatched-bracket and method-start motions: `[[`/`]]` (the
  previous/next line starting with `{` in column one, or an nroff
  section macro), `[(`/`])` and `[{`/`]}` (the previous/next unmatched
  `(`/`)` or `{`/`}`, reusing the same escaped-bracket and smart-quote
  handling as `%`), and `[m`/`]m` (the previous/next method-start `{`,
  skipping any block already open at the cursor). New
  `motion::section`/`unmatched_bracket`/`method_start` (#3935).
- Screen-line motions on wrapped lines: `gj`/`gk` (and `g<Down>`/`g<Up>`)
  move by screen line, `g0`/`g<Home>`, `g^`, `g$`/`g<End>` and `gm` work
  on the wrap segment the cursor sits in, plus `gM` (`[N]gM`: N% of the
  line text) and `[N]go` (byte N of the buffer). New `HostContext`
  fields `window_width` (default 80), `wrap` (default on) and `linebreak`
  (default off) say how the host wraps; `motion::wrap_segments` is the
  segmentation both these motions and `quadraui-editor`'s wrapped paint
  plan use, and `motion::screen_vertical`/`screen_line_*`/
  `line_text_percent`/`byte_offset` expose each motion standalone (#3934).
- The operator-pending grammar (`d`/`y`/`c`/…) now composes with a mark
  motion (`` d`a ``, `d'a`), `;`/`,` repeating the last `f`/`F`/`t`/`T`,
  `v`/`V`/`Ctrl-V` forcing a pending operator's motion type (`:h o_v`), the
  linewise motions `_`/`+`/`-`/`M`, and `gn`/`gN` (`:h gn`) as its own text
  object; `gn`/`gN` also work standalone, selecting the match as a Visual
  selection, and `cgn`/`dgn` dot-repeat onto the next match the same way
  Neovim's own `*cgnX<Esc>.` does (#3770).
- `VimEngine::last_key_outcome`: reports whether the most recent key (or
  key sequence) was consumed by a complete command, is still pending on
  more keys, or matched no binding in this crate's grammar at all
  (`quadraui_text::KeyOutcome`) — a host's fallback path for running its
  own bindings (`zo`, `gt`, `K`, `ZZ`, `gx`, `]c`, a leader key, a Lua
  mapping, …) for exactly the keys this crate declined (#3772).
- `VimEngine::register`: reads a register's current content (text plus
  its linewise flag) from this engine's own default register store — for
  a host reading back what a `y`/`d` just wrote (the unnamed register,
  `'"'`) without driving a full operator through it itself.

### Changed

- `HostContext::autoindent` is the `'autoindent'` on/off option (`bool`);
  the indent text itself comes from `HostHooks::autoindent` (#4048).

- `VimEngine::submit_command_line` (and `:`'s own `<CR>`) now surfaces the
  typed line as `Effect::ExCommand` instead of `Effect::HostCommand`, so a
  host can tell `:gd<CR>` (ex syntax that happens to name a command `gd`)
  apart from the bare `gd` keychord, which still forwards as
  `Effect::HostCommand` (#3772).
- `gf`/`gF`/`gt`/`gT` (and any other unrecognised `g`/`z` continuation
  that isn't a mark/register-name argument) no longer swallow the key
  typed right after them — each is now a complete, unimplemented two-key
  chord reported via `KeyOutcome::Unhandled` naming both keys, and the
  next key runs as its own fresh command instead of being discarded
  (#3772).
- `Z`/`[`/`]` now also swallow their own next key as a two-key
  `KeyOutcome::Unhandled` chord, the same as `g`/`z`. This is a visible
  behaviour change for the few bindings this crate didn't already
  implement under those prefixes (`[{`, `]}`, `[M`, …): the second key no
  longer runs as an unrelated fresh command (#3772).

### Removed

- `HostContext::fold_query`, `HostContext::abbrev_lookup` and `FoldQuery`,
  deprecated since 0.1.4 — use `HostContext::hooks` (#4048).

### Fixed

- `.` after a Visual-mode change applies the operator to the same amount of
  text as the original selection, starting at the cursor, as `:h
  visual-repeat` specifies (#3846): the same number of characters on one
  line, the same number of lines (ending at the same column) across lines,
  or the same rows and width blockwise, with a `$`-extended selection
  reaching each line's end. It no longer re-runs the keys that built the
  selection, so `viwdw.` on `a bb ccc` deletes one character of `bb`, the
  size `iw` selected on `a`. A count typed before such a `.` is ignored, as
  in Vim.

- An unbound `Ctrl`/`Alt`/`Cmd` chord in Normal, Visual, operator-pending,
  Insert or Replace mode is now consumed as "not handled" instead of
  falling through to its unmodified letter's own binding, which could
  delete text or enter Insert (`vj<C-d>` now scrolls instead of deleting
  the selection; `v<C-c>` now leaves Visual instead of deleting and
  entering Insert; `<C-s>` in Normal mode is now a no-op instead of
  deleting a character and entering Insert) — a macOS Option- or Windows
  AltGr-composed printable character (an umlaut, `{`, `@`, …) still types
  or moves normally, since it is typed text rather than a chord. The same
  guard now also covers every Normal-mode pending state waiting on its own
  next key (`r`, `` ` ``/`'`, `m`, `q`, `"`), so `r<C-c>`/`vr<C-d>` cancel
  instead of replacing. An unrecognised operator motion or `g`/`z` command
  now cancels its whole chord, including the argument of an
  `f`/`F`/`t`/`T`/`r`/`` ` ``/`'`/`"`/`m`/`q`/`@`-shaped key, instead of
  leaving that argument to run as an unrelated fresh command (`` d`a ``);
  an unimplemented operator-shaped `g`/`z` command (`gq`, `gw`, `zf`) now
  parses and discards its full motion/text-object argument the same way
  `d`/`y`/`c` do, instead of swallowing only one key (`gqap`, `gwap`,
  `zfjdd`). `Ctrl-C` and `Ctrl-[` are now bound as `Escape` in Insert,
  Replace and Visual mode. Visual mode now binds the scroll keys
  `Ctrl-D`/`Ctrl-U`/`Ctrl-F`/`Ctrl-B`/`Ctrl-E`/`Ctrl-Y` and `H`/`M`/`L`
  (#3768).
- An operator's own typed count and its motion's now multiply into one
  before `G`/`gg`/`%`/`H`/`L` resolve their target, the same way every
  other counted motion already combined them: `2dG` on a 5-line file now
  deletes lines 1-2 instead of the whole buffer, `d2G`/`2d2G` combine the
  same way, and `2dgg`/`dH`/`dL`/counted `d%` now work as operator
  motions. Visual mode's `3gg` now reaches line 3 instead of falling back
  to line 1 (`V3G` already honoured its count). A typed count that would
  make `p`/`P`/`gp`/`gP` generate more than 100,000,000 bytes of text now
  reports back with a message instead of aborting the process on
  allocation failure, a typed count on `i`/`a`/`A`/`o`/`O`/`R` that would
  replay the session's own recorded keys past that same byte ceiling now
  reports back with a message instead of hanging, `Ctrl-F` with a huge
  count returns as soon as further paging has no effect instead of
  spinning through the rest of it, and every operator/motion count
  combination saturates instead of overflowing (#3769).
- Every motion, search and text object that fails to find its target or
  move now sets `VimEngine::command_failed`, matching Neovim's
  bell-on-failure semantics — previously only `f`/`F`/`t`/`T` and `j`/`k`
  did. `w`/`W`/`b`/`B`/`e`/`E`/`ge`/`gE`, `%`, `(`/`)`, `{`/`}`, `$`/`g_`
  with a count past the buffer's end, `/`/`?`/`n`/`N`/`*`/`#` with no
  match, and every `i`/`a` text object with no enclosing word, sentence,
  paragraph, bracket, quote or tag now abort a macro replay or dot-repeat
  right there instead of running its later keys as if the failed command
  had succeeded — this is what makes a self-referential macro like
  `qqxw@qq@q` terminate exactly where Neovim does (#3845).

## [0.1.2] - 2026-12-23

### Added

- `item_search`: runs `vim_regex` pattern matching over a host-owned flat
  sequence of non-text items (spreadsheet cells, table rows, tree labels)
  instead of a `TextBuffer`'s lines -- `ItemMatcher` for `\c`/`\C` and
  `'ignorecase'`/`'smartcase'`, `find_item_match` for wrapping
  `n`/`N`-style next/previous search, and `pattern_for_item_text` for
  `*`/`#`'s own "search for the current item's text" -- the word-bounded
  form only adds `\<`/`\>` on the side of the item's text that is itself a
  keyword char, so it still matches cells like `"$100"` or `"40%"` whose
  text starts or ends on punctuation. `ItemMatch::to_char_range` and
  `ItemMatcher::item_matches_chars` convert `vim_regex`'s byte-offset
  matches into the `char`-column units a `RangeLayer` decoration needs
  (#3578).
- Visual modes: `v`, `V` and `Ctrl-V` with operators, text objects and
  blockwise `I`/`A`, plus blockwise registers.
- Dot-repeat (`.`) for every operator, motion and text-object command.
- Macros: `q{reg}` recording, `@{reg}` and `@@` playback, with counts.

## [0.1.1] - 2026-12-19

### Added

- Published to crates.io: `readme` (pointing at this crate's own
  `README.md`, unlike the sibling editor-layer crates which point above
  their crate dir at the repo-root README), `documentation`, `keywords`,
  `categories`, a declared `rust-version` floor and tarball `exclude`
  hygiene, plus the `LICENSE-MIT`/`LICENSE-APACHE` symlinks the packaged
  tarball needs (#3392).

### Fixed

- The `quadraui-text` path dependency now carries an explicit `version`
  requirement; a version-less path dependency fails `cargo package`'s
  and `cargo publish`'s registry resolution (#3392).
