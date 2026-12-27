# quadraui-vim

A Vim modal-editing engine for quadraui's editor layers: `VimEngine` turns
a sequence of `quadraui_text::Key`s into `quadraui_text::Edit`s applied
to a host's `quadraui_text::TextBuffer`, plus `quadraui_text::Effect`s
the host carries out. It holds no buffer, no rendering, and no host-specific
policy of its own — see the crate's `src/lib.rs` module doc for the full
shape (`Mode`, `HostContext`, `motion`, `textobj`, `vim_regex`, `digraphs`).

This crate is verified against a corpus of Neovim-recorded fixtures vendored
from `vimcode` (`tests/corpus/*.toml`, run by `tests/conformance.rs`). Most
of Vim's surface is a *lot* of surface — this file tracks, per corpus area,
how much of it this crate implements today, so "is X supported" has one
place to check instead of reading the conformance runner's deviation lists.

## Supported subset

One row per corpus area (`tests/corpus/README.md` lists where each one comes
from); "Pass rate" is `tests/conformance.rs`'s own count the last time this
table was updated — rerun `cargo test -p quadraui-vim --test conformance` to
see it move.

Every case in every area runs — there is no by-area skip — so a case not
listed in `tests/conformance.rs`'s `KNOWN_DEVIATIONS` either passes or is a
regression the suite already fails on. "What isn't" below names each area's
*kind* of deviation, not every individual label; `KNOWN_DEVIATIONS` itself has
the full, one-reason-per-case list.

| Area | Pass rate | What's covered | What isn't |
|---|---|---|---|
| **INS** (Insert/Replace mode — this crate's current focus) | 78/103 | Entry (`i I a A o O gi gI`, counts on `i`/`a`/`o`); `R`; `<BS> <Del> Ctrl-W Ctrl-U Ctrl-H Ctrl-T Ctrl-D Ctrl-R{reg} Ctrl-A Ctrl-@ Ctrl-V{char} Ctrl-K{digraph} Ctrl-O{cmd}`; the four arrows (breaking the count/`.`-repeat and the undo group); `<CR>`/`<Tab>` honoring `'shiftwidth'`/`'expandtab'`/`'tabstop'`; `'autoindent'` via `HostContext::autoindent` (including the untyped-indent-removal rule); completion keys (`Ctrl-N`/`Ctrl-P`/`Ctrl-X{sub}`) forwarded as `Effect::HostCommand`, no completion logic in this crate; `.` dot-repeat of a whole Insert/Replace session | `'smarttab'`/`'softtabstop'` rounding within the indent for `<BS>`/`<Tab>`; `Ctrl-E`/`Ctrl-Y` (copy char from the line above/below); word-wise/shifted arrows (`<C-Left>`/`<S-Right>`/…); anything a fixture reaches through an embedded `:`-command (`:set`, `:s`) — this crate has no command-line mode yet |
| **ABBREV** | 3/10 (mechanism implemented, corpus mostly unreachable) | `HostContext::abbrev_lookup`: a host-supplied word → expansion table, triggered on a non-keyword character, `<CR>`, or `<Esc>` with nothing typed after; a `Ctrl-V`-escaped character never triggers it. Covered by `src/insert.rs`'s own unit tests, which set the hook directly. The 3 passing cases are ones where no abbreviation fires either way (`Ctrl-V` suppression, mid-word, command-line) | Every other vendored fixture defines its abbreviation with `:iabbrev`/`:cabbrev` typed as real keystrokes, which needs command-line mode and isn't reachable without it |
| WORD | 162/186 | `w`/`W`/`b`/`B`/`e`/`E`/`ge`/`gE` and friends (see `src/engine.rs`'s module doc) | Section/method/`#if` motions (`]]`, `[m`, `]#`, …), screen-line motions (`g0`, `gm`, …), and `'virtualedit'` |
| MISC | 88/103 | A cross-section of this crate's working grammar — motions, operators with registers, Visual, marks, undo, macros, numbers — each exercised by its own small fixture | `:`-command-dependent fixtures (`&`/`g&`, `.` after `:normal`/`:g`); `gq`/`gw` formatting; tab-width-aware `r`/`gR`; Replace mode's `<BS>` past the session's own start; `gv` after a Visual-mode put |
| OP | 232/267 | `d`/`y`/`c`/`>`/`<`/`=`/`gq`/`gw`/`!` combined with motions and text objects, `x`/`X`/`D`/`Y`, `p`/`P`/`gp`/`gP`, operator counts | Mark/search-repeat motions as an operator's own target, Visual-mode force (`dvj`, `d<C-v>j`, …), `]p`/`[p`, `:set`-dependent shift variants, a real `=` indenter, `gq`/`gw` reflow, `!` filtering, and grapheme-cluster-aware `x`/`r` |
| OPT | 4/7 | `'whichwrap'`'s Normal-mode `h`/`l` line-wrap | `'backspace'` (not read at all) and `'whichwrap'` inside Visual mode's own `<BS>` |
| BOOL_OPT | 3/10 | `'magic'` search (the default; dot is already a wildcard), `:s` no-ops that happen to match either way | `'nomagic'`, `:s` (ex layer), `'smartindent'`/`'cindent'` |
| DOT | 50/65 | `.` for every operator/motion/text-object/Insert command this crate implements, with counts | `&`/`g&`/`@:` (ex layer), numbered-register redo-increment, cursor-repositioning-mid-insert replay semantics |
| EX | 49/269 | Nothing that depends on a `:`-command actually running — passes here are motion/selection fixtures whose expectation holds regardless | `:s`, `:g`/`:v`, `:t`/`:m`/`:co`, `:d`/`:y`/`:pu`, `:>`/`:<`, `:sort`, `:retab`, `:undo`, line-address jumps, `:normal`, `:!`, `:enew`, `:earlier`, `:startinsert` — this crate has no ex-command grammar at all yet |
| FOLD | 25/56 | Non-fold-related fixtures in the same file (plain motions/edits that don't depend on a fold actually existing) | Folding itself (`zf`/`zo`/`zc`/`za`/`zM`/`zR`/`zC`/`zF`/`zj`/`zk`/`]z`/`[z`, `'foldmethod'`, an operator or scroll crossing a closed fold, `:fold`/`:foldclose`/`:folddoopen`/`:folddoclosed`) isn't implemented at all |
| MAC | 22/23 | Recording and replaying a macro (`q`/`@`/`@@`), including counts and nested replay | A macro containing an embedded `:s` (ex layer) |
| MAP | 2/8 | Fixtures whose mapping happens not to change the outcome | Key mapping (`:map`/`:nmap`/`:noremap`/`:inoremap`/`:onoremap`, leader expansion, recursive-chase depth guard) isn't implemented — `HostContext` has no map table |
| MARK | 52/56 | Marks, the jump list and the change list | `` `] `` after a yank (no `Edit` to track), marks as an operator's motion target, `` `[ ``/`` `] `` after `:s` |
| NUM | 54/54 | `Ctrl-A`/`Ctrl-X` increment/decrement, counts, and `'nrformats'` (hex/octal/alpha) | — |
| NVIM | 171/183 | Single-buffer rows mined from Neovim's own test suite | `dd`/`cc` count-clamping at the buffer's end, `j` on the last line, ex-address `:put`/`:k`/`:mark`, `` da` ``, `dG`'s trailing-newline preservation |
| REG | 34/44 | Named (`a`-`z`/`A`-`Z`), numbered (`0`-`9`), unnamed, blackhole and small-delete registers with `d`/`y`/`c`/`p`/`P` | `":`/`"/` (last command/search registers), `Ctrl-R{reg}` in Insert (host-callback seam, not this store), `"=` (expression register) |
| SCROLL | 72/81 | `Ctrl-D`/`Ctrl-U`/`Ctrl-F`/`Ctrl-B`/`Ctrl-E`/`Ctrl-Y`, `H`/`M`/`L`, `zt`/`zz`/`zb` | `dM` (as an operator's motion), `'scrolloff'`, horizontal scroll (`zl`/`zh`/`zL`/`zH`/`ze`/`zs`) |
| SEARCH | 74/85 | `/`, `?`, `n`, `N`, `*`, `#`, `g*`, `g#`, search offsets, operator-composed search | `'ignorecase'`/`'smartcase'` combined with `:s`, `gn`/`gN`/`gd`, `* then :s//` |
| TO | 121/122 | Operator + text-object composition | `=ip` (same missing-indenter gap as `OP`'s `=`) |
| UNDO | 38/44 | `u`/`Ctrl-R`/`U` with counts, undo groups, an arrow key mid-Insert starting a new undo step | `U`'s real per-line toggle semantics, `Ctrl-G u`, `u` after `:%s` (ex layer), `g-`/`g+` undo-tree branches |
| VB | 54/54 | Visual-block (`Ctrl-V`) `d`/`I`/`A`/`$A`/… | — |
| VIS | 97/101 | Charwise/linewise/blockwise Visual with operators | `:normal`/a bare range-then-command inside Visual, Visual-mode `=`, `gq` |

## Differential fuzz harness

`tests/conformance.rs` above checks this crate's own `VimEngine` against a
*fixed, vendored* set of Neovim-recorded fixtures. `tools/vimfuzz/` instead
drives the **shipped path** — `quadraui::app::EditorWidget::vim`, the same
widget an app embeds — against a **live** `nvim --embed`, over a seeded,
regenerable batch of cases rather than a fixed corpus. The two catch
different things: the vendored corpus pins known behaviour so it can't
silently regress; this harness turns up behaviour nobody wrote a fixture
for yet.

Three pieces:

- `tools/vimfuzz/src/gen.rs` — a seeded case generator (`vimfuzz generate
  --seed <n> --count <n>`): the same seed always produces the same batch,
  so a mismatch is reproducible by rerunning it, or saved and replayed with
  `nvim_compare.py --cases`.
- `tools/vimfuzz/src/main.rs` (binary `vimfuzz`) — `vimfuzz run` reads
  those cases from stdin, drives each one through a fresh `EditorWidget::vim`
  session, and prints the resulting text, cursor, mode and unnamed register
  (`"`) as JSON, one line per case.
- `tools/vimfuzz/nvim_compare.py` — runs the same cases against a real
  `nvim --embed --headless` (via `pynvim`) and diffs the two sides' text,
  cursor, mode and unnamed register, printing a ready-to-paste repro case
  for every mismatch.

Run it (needs `pip install pynvim` and an `nvim` binary on `PATH`):

```sh
cargo build -p quadraui-vimfuzz
tools/vimfuzz/nvim_compare.py --seed 1 --count 300 --jobs 8
```

`.github/workflows/vimfuzz.yml` runs it nightly (and on
`workflow_dispatch`) against a pinned Neovim release over a fixed set of
seeds; a red run's log carries a ready-to-paste `[[case]]` TOML fixture
for each mismatch. The same workflow's `broken-motion` job deliberately
breaks the `w` motion and asserts the harness then fails, so a harness
that silently stopped comparing anything cannot stay green.

Independently of this harness, `tests/conformance.rs` above asserts
`expect.regs`/`expect.scroll_top` when a fixture names them.
