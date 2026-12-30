#!/usr/bin/env python3
"""Generate the "Vim feature support" table and write it into every
editor-layer crate's README (`quadraui-vim`, `quadraui-text`,
`quadraui-edit`, `quadraui-editor`, `quadraui-syntax`).

Only the `Area`/`Pass rate` columns are computed mechanically, from
`quadraui-vim/tests/corpus/*.toml` (one `[[case]]` block per fixture) and
the `KNOWN_DEVIATIONS` list in `quadraui-vim/tests/conformance.rs` (every
case that doesn't yet match Neovim's recorded `expect`, by area). A case
not listed there either passes or is a regression the conformance suite
already fails on, so `pass = total - known_deviations` for a given area
matches `tests/conformance.rs`'s own per-area summary line exactly, as
long as that suite is green.

The "What's covered"/"what isn't" prose is this script's own data
(`AREA_NOTES` below): the corpus and `KNOWN_DEVIATIONS` carry individual
case labels and per-case reasons, not an area-level summary, so there is
nothing mechanical to derive that prose from. Update `AREA_NOTES` by hand
when an area's covered/uncovered shape changes; the numbers regenerate
themselves.

Usage:
    tools/gen_vim_feature_table.py            # regenerate every README in place
    tools/gen_vim_feature_table.py --check    # exit 1 if any README is stale

Every target README must already contain the sentinel markers
(`BEGIN_MARKER`/`END_MARKER` below) this script replaces the text between —
it never creates a README from nothing, only keeps the generated section of
one that already exists in sync with the corpus.
"""

import re
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
VIM_CRATE = REPO_ROOT / "quadraui-vim"
CORPUS_DIR = VIM_CRATE / "tests" / "corpus"
CONFORMANCE_RS = VIM_CRATE / "tests" / "conformance.rs"

BEGIN_MARKER = "<!-- BEGIN GENERATED: tools/gen_vim_feature_table.py -->"
END_MARKER = "<!-- END GENERATED: tools/gen_vim_feature_table.py -->"

# Display order (not alphabetical): INS leads because it's this crate's
# current focus, same order the table has always read in. `area` is the
# corpus file stem (`tests/corpus/<area>.toml`) and the `KNOWN_DEVIATIONS`
# tuple's first element; `display` is the table's row label.
AREA_ORDER = [
    ("ins", "INS (Insert/Replace mode — this crate's current focus)"),
    ("abbrev", "ABBREV"),
    ("word", "WORD"),
    ("misc", "MISC"),
    ("op", "OP"),
    ("opt", "OPT"),
    ("bool_opt", "BOOL_OPT"),
    ("dot", "DOT"),
    ("ex", "EX"),
    ("fold", "FOLD"),
    ("mac", "MAC"),
    ("map", "MAP"),
    ("mark", "MARK"),
    ("num", "NUM"),
    ("nvim", "NVIM"),
    ("reg", "REG"),
    ("scroll", "SCROLL"),
    ("search", "SEARCH"),
    ("to", "TO"),
    ("undo", "UNDO"),
    ("vb", "VB"),
    ("vis", "VIS"),
]

# (what's covered, what isn't), by area. Hand-maintained — see the module
# doc above for why this can't be derived from the deviation list.
AREA_NOTES = {
    "ins": (
        "Entry (`i I a A o O gi gI`, counts on `i`/`a`/`o`); `R`; "
        "`<BS> <Del> Ctrl-W Ctrl-U Ctrl-H Ctrl-T Ctrl-D Ctrl-R{reg} "
        "Ctrl-A Ctrl-@ Ctrl-V{char} Ctrl-K{digraph} Ctrl-O{cmd}`; the "
        "four arrows (breaking the count/`.`-repeat and the undo group); "
        "`<CR>`/`<Tab>` honoring `'shiftwidth'`/`'expandtab'`/`'tabstop'`; "
        "`'autoindent'` via `HostContext::autoindent` (including the "
        "untyped-indent-removal rule); completion keys "
        "(`Ctrl-N`/`Ctrl-P`/`Ctrl-X{sub}`) forwarded as "
        "`Effect::HostCommand`, no completion logic in this crate; `.` "
        "dot-repeat of a whole Insert/Replace session",
        "`'smarttab'`/`'softtabstop'` rounding within the indent for "
        "`<BS>`/`<Tab>`; `Ctrl-E`/`Ctrl-Y` (copy char from the line above/"
        "below); word-wise/shifted arrows (`<C-Left>`/`<S-Right>`/…); "
        "anything a fixture reaches through an embedded `:`-command "
        "(`:set`, `:s`) — this crate has no command-line mode yet",
    ),
    "abbrev": (
        "`HostContext::abbrev_lookup`: a host-supplied word → expansion "
        "table, triggered on a non-keyword character, `<CR>`, or `<Esc>` "
        "with nothing typed after; a `Ctrl-V`-escaped character never "
        "triggers it. Covered by `src/insert.rs`'s own unit tests, which "
        "set the hook directly. The passing cases are ones where no "
        "abbreviation fires either way (`Ctrl-V` suppression, mid-word, "
        "command-line)",
        "Every other vendored fixture defines its abbreviation with "
        "`:iabbrev`/`:cabbrev` typed as real keystrokes, which needs "
        "command-line mode and isn't reachable without it",
    ),
    "word": (
        "`w`/`W`/`b`/`B`/`e`/`E`/`ge`/`gE` and friends (see "
        "`src/engine.rs`'s module doc)",
        "Section/method/`#if` motions (`]]`, `[m`, `]#`, …), screen-line "
        "motions (`g0`, `gm`, …), and `'virtualedit'`",
    ),
    "misc": (
        "A cross-section of this crate's working grammar — motions, "
        "operators with registers, Visual, marks, undo, macros, numbers "
        "— each exercised by its own small fixture",
        "`:`-command-dependent fixtures (`&`/`g&`, `.` after "
        "`:normal`/`:g`); `gq`/`gw` formatting; tab-width-aware `r`/`gR`; "
        "Replace mode's `<BS>` past the session's own start; `gv` after a "
        "Visual-mode put",
    ),
    "op": (
        "`d`/`y`/`c`/`>`/`<`/`=`/`gq`/`gw`/`!` combined with motions and "
        "text objects, `x`/`X`/`D`/`Y`, `p`/`P`/`gp`/`gP`, operator "
        "counts",
        "Mark/search-repeat motions as an operator's own target, "
        "Visual-mode force (`dvj`, `d<C-v>j`, …), `]p`/`[p`, "
        "`:set`-dependent shift variants, a real `=` indenter, `gq`/`gw` "
        "reflow, `!` filtering, and grapheme-cluster-aware `x`/`r`",
    ),
    "opt": (
        "`'whichwrap'`'s Normal-mode `h`/`l` line-wrap",
        "`'backspace'` (not read at all) and `'whichwrap'` inside Visual "
        "mode's own `<BS>`",
    ),
    "bool_opt": (
        "`'magic'` search (the default; dot is already a wildcard), `:s` "
        "no-ops that happen to match either way",
        "`'nomagic'`, `:s` (ex layer), `'smartindent'`/`'cindent'`",
    ),
    "dot": (
        "`.` for every operator/motion/text-object/Insert command this "
        "crate implements, with counts",
        "`&`/`g&`/`@:` (ex layer), numbered-register redo-increment, "
        "cursor-repositioning-mid-insert replay semantics",
    ),
    "ex": (
        "Nothing that depends on a `:`-command actually running — passes "
        "here are motion/selection fixtures whose expectation holds "
        "regardless",
        "`:s`, `:g`/`:v`, `:t`/`:m`/`:co`, `:d`/`:y`/`:pu`, `:>`/`:<`, "
        "`:sort`, `:retab`, `:undo`, line-address jumps, `:normal`, "
        "`:!`, `:enew`, `:earlier`, `:startinsert` — this crate has no "
        "ex-command grammar at all yet",
    ),
    "fold": (
        "Non-fold-related fixtures in the same file (plain motions/edits "
        "that don't depend on a fold actually existing)",
        "Folding itself (`zf`/`zo`/`zc`/`za`/`zM`/`zR`/`zC`/`zF`/`zj`/"
        "`zk`/`]z`/`[z`, `'foldmethod'`, an operator or scroll crossing a "
        "closed fold, "
        "`:fold`/`:foldclose`/`:folddoopen`/`:folddoclosed`) isn't "
        "implemented at all",
    ),
    "mac": (
        "Recording and replaying a macro (`q`/`@`/`@@`), including "
        "counts and nested replay",
        "A macro containing an embedded `:s` (ex layer)",
    ),
    "map": (
        "Fixtures whose mapping happens not to change the outcome",
        "Key mapping (`:map`/`:nmap`/`:noremap`/`:inoremap`/`:onoremap`, "
        "leader expansion, recursive-chase depth guard) isn't "
        "implemented — `HostContext` has no map table",
    ),
    "mark": (
        "Marks, the jump list and the change list",
        "`` `] `` after a yank (no `Edit` to track), marks as an "
        "operator's motion target, `` `[ ``/`` `] `` after `:s`",
    ),
    "num": (
        "`Ctrl-A`/`Ctrl-X` increment/decrement, counts, and "
        "`'nrformats'` (hex/octal/alpha)",
        "—",
    ),
    "nvim": (
        "Single-buffer rows mined from Neovim's own test suite",
        "`dd`/`cc` count-clamping at the buffer's end, `j` on the last "
        "line, ex-address `:put`/`:k`/`:mark`, `` da` ``, `dG`'s "
        "trailing-newline preservation",
    ),
    "reg": (
        "Named (`a`-`z`/`A`-`Z`), numbered (`0`-`9`), unnamed, blackhole "
        "and small-delete registers with `d`/`y`/`c`/`p`/`P`",
        '`":`/`"/` (last command/search registers), `Ctrl-R{reg}` in '
        'Insert (host-callback seam, not this store), `"=` (expression '
        "register)",
    ),
    "scroll": (
        "`Ctrl-D`/`Ctrl-U`/`Ctrl-F`/`Ctrl-B`/`Ctrl-E`/`Ctrl-Y`, "
        "`H`/`M`/`L`, `zt`/`zz`/`zb`",
        "`dM` (as an operator's motion), `'scrolloff'`, horizontal "
        "scroll (`zl`/`zh`/`zL`/`zH`/`ze`/`zs`)",
    ),
    "search": (
        "`/`, `?`, `n`, `N`, `*`, `#`, `g*`, `g#`, search offsets, "
        "operator-composed search",
        "`'ignorecase'`/`'smartcase'` combined with `:s`, `gn`/`gN`/`gd`, "
        "`* then :s//`",
    ),
    "to": (
        "Operator + text-object composition",
        "`=ip` (same missing-indenter gap as `OP`'s `=`)",
    ),
    "undo": (
        "`u`/`Ctrl-R`/`U` with counts, undo groups, an arrow key "
        "mid-Insert starting a new undo step, `U`'s real per-line "
        "undo/redo toggle",
        "`u` after `:%s` (ex layer), `g-`/`g+` undo-tree branches",
    ),
    "vb": (
        "Visual-block (`Ctrl-V`) `d`/`I`/`A`/`$A`/…",
        "—",
    ),
    "vis": (
        "Charwise/linewise/blockwise Visual with operators",
        "`:normal`/a bare range-then-command inside Visual, Visual-mode "
        "`=`, `gq`",
    ),
}

# Every README this script writes the generated block into, relative to
# `REPO_ROOT`.
TARGET_READMES = [
    "quadraui-vim/README.md",
    "quadraui-text/README.md",
    "quadraui-edit/README.md",
    "quadraui-editor/README.md",
    "quadraui-syntax/README.md",
]

CASE_RE = re.compile(r"^\[\[case\]\]", re.MULTILINE)
# A `(area, label)` tuple from `KNOWN_DEVIATIONS`, whether written on one
# line (`("area", "label"),`) or spread across several (the `rustfmt`
# shape a long label line wraps to).
DEVIATION_RE = re.compile(
    r'\(\s*"([a-z_]+)"\s*,\s*"((?:\\.|[^"\\])*)"\s*,?\s*\)', re.DOTALL
)


def area_totals():
    """`{area: case_count}` for every area in `AREA_ORDER`, counted
    straight from `tests/corpus/<area>.toml`'s `[[case]]` blocks."""
    totals = {}
    for area, _ in AREA_ORDER:
        path = CORPUS_DIR / f"{area}.toml"
        text = path.read_text(encoding="utf-8")
        totals[area] = len(CASE_RE.findall(text))
    return totals


def area_known_deviations():
    """`{area: known_deviation_count}` parsed out of `KNOWN_DEVIATIONS` in
    `tests/conformance.rs`. An area with no entries at all (`NUM`, `VB`
    today) is simply absent from the returned dict."""
    src = CONFORMANCE_RS.read_text(encoding="utf-8")
    start = src.index("const KNOWN_DEVIATIONS")
    start = src.index("[", start)
    end = src.index("\n];", start)
    body = src[start:end]
    counts: dict[str, int] = {}
    for area, _ in DEVIATION_RE.findall(body):
        counts[area] = counts.get(area, 0) + 1
    return counts


def render_table():
    totals = area_totals()
    deviations = area_known_deviations()

    lines = [
        "One row per corpus area (`quadraui-vim/tests/corpus/README.md` lists",
        "where each one comes from); \"Pass rate\" is `total cases - "
        "KNOWN_DEVIATIONS` for that area, computed by "
        "`tools/gen_vim_feature_table.py` from `quadraui-vim/tests/corpus/*.toml`"
        " and `quadraui-vim/tests/conformance.rs` — rerun it after either"
        " changes, and run `cargo test -p quadraui-vim --test conformance` to"
        " see the real suite agree.",
        "",
        "Every case in every area runs — there is no by-area skip — so a case not",
        "listed in `quadraui-vim/tests/conformance.rs`'s `KNOWN_DEVIATIONS`",
        "either passes or is a regression the suite already fails on. \"What",
        "isn't\" below names each area's *kind* of deviation, not every",
        "individual label; `KNOWN_DEVIATIONS` itself has the full,",
        "one-reason-per-case list.",
        "",
        "| Area | Pass rate | What's covered | What isn't |",
        "|---|---|---|---|",
    ]
    for area, display in AREA_ORDER:
        total = totals[area]
        dev = deviations.get(area, 0)
        passed = total - dev
        covered, not_covered = AREA_NOTES[area]
        lines.append(f"| **{display}** | {passed}/{total} | {covered} | {not_covered} |")
    return "\n".join(lines) + "\n"


def generated_block():
    return f"{BEGIN_MARKER}\n{render_table()}{END_MARKER}\n"


def splice(readme_text: str, path: Path) -> str:
    if BEGIN_MARKER not in readme_text or END_MARKER not in readme_text:
        raise SystemExit(
            f"{path}: missing the generated-table markers "
            f"({BEGIN_MARKER!r} / {END_MARKER!r}) — add them once by hand, "
            "then rerun this script to fill in the table between them."
        )
    start = readme_text.index(BEGIN_MARKER)
    end = readme_text.index(END_MARKER) + len(END_MARKER)
    return readme_text[:start] + generated_block().rstrip("\n") + readme_text[end:]


def main():
    check_only = "--check" in sys.argv[1:]
    stale = []
    for rel in TARGET_READMES:
        path = REPO_ROOT / rel
        if not path.exists():
            raise SystemExit(
                f"{rel}: does not exist — create it with the generated-table "
                f"markers ({BEGIN_MARKER!r} / {END_MARKER!r}) before running "
                "this script."
            )
        before = path.read_text(encoding="utf-8")
        after = splice(before, path)
        if after != before:
            if check_only:
                stale.append(rel)
            else:
                path.write_text(after, encoding="utf-8")
                print(f"updated {rel}")
    if check_only:
        if stale:
            print("stale README(s), rerun without --check to fix:")
            for rel in stale:
                print(f"  {rel}")
            return 1
        print("every README's generated vim feature table is up to date")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
