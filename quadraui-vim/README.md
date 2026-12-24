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

| Area | Pass rate | What's covered | What isn't |
|---|---|---|---|
| **INS** (Insert/Replace mode — this crate's current focus) | 73/95 | Entry (`i I a A o O gi gI`, counts on `i`/`a`/`o`); `R`; `<BS> <Del> Ctrl-W Ctrl-U Ctrl-H Ctrl-T Ctrl-D Ctrl-R{reg} Ctrl-A Ctrl-@ Ctrl-V{char} Ctrl-K{digraph} Ctrl-O{cmd}`; the four arrows (breaking the count/`.`-repeat and the undo group); `<CR>`/`<Tab>` honoring `'shiftwidth'`/`'expandtab'`/`'tabstop'`; `'autoindent'` via `HostContext::autoindent` (including the untyped-indent-removal rule); completion keys (`Ctrl-N`/`Ctrl-P`/`Ctrl-X{sub}`) forwarded as `Effect::HostCommand`, no completion logic in this crate; `.` dot-repeat of a whole Insert/Replace session | `'smarttab'`/`'softtabstop'` rounding within the indent for `<BS>`/`<Tab>`; `Ctrl-E`/`Ctrl-Y` (copy char from the line above/below); anything a fixture reaches through an embedded `:`-command (`:set`, `:s`) — this crate has no command-line mode yet; `Ctrl-R`/completion fixtures that need an operator (`yy`, paste) this crate doesn't implement to populate what they read |
| **ABBREV** | 0/10 (mechanism implemented, corpus unreachable) | `HostContext::abbrev_lookup`: a host-supplied word → expansion table, triggered on a non-keyword character, `<CR>`, or `<Esc>` with nothing typed after; a `Ctrl-V`-escaped character never triggers it. Covered by `src/insert.rs`'s own unit tests, which set the hook directly | Every vendored ABBREV fixture defines its abbreviation with `:iabbrev`/`:cabbrev` typed as real keystrokes, which needs command-line mode and isn't reachable without it — the whole area stays in `EXPECTED_UNSUPPORTED_AREAS` for that reason, not because the hook itself is missing |
| WORD | 148/186 | `w`/`W`/`b`/`B`/`e`/`E`/`ge`/`gE` and friends (see `src/engine.rs`'s module doc) | Section/method/`#if` motions (`]]`, `[m`, `]#`, …), screen-line motions (`g0`, `gm`, …), anything needing an operator, `p`, `>>`, `u`, `:`, `/`, `H`, or `'virtualedit'` |
| MISC | 14/103 | The handful of cases that are pure motions/counts under the hood | Everything else needing an operator, registers, marks, `:`, or search |
| OP, OPT | 2/267, 2/7 | A couple of motion-only edge cases reachable without the operator grammar itself | Operators (`d`/`c`/`y`/`>`/`<`/…) aren't implemented yet — a separate, later issue |
| BOOL_OPT, DOT, EX, FOLD, MAC, MAP, MARK, NUM, REG, SCROLL, SEARCH, TO, UNDO, VB, VIS | 0 (area not yet implemented) | — | Each needs grammar this crate doesn't have yet: registers and marks, `:`-command/command-line mode, folds, macros, key mapping, scrolling, search, undo/redo, Visual mode, `g`-prefixed numeric commands. Tracked as later issues, not a gap in this one |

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
