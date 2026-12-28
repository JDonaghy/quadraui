#!/usr/bin/env python3
"""Differential fuzz harness, Neovim side.

Generates a seeded batch of cases (via the `vimfuzz generate` Rust
binary, `src/gen.rs`), runs each one through `EditorWidget::vim` (via
`vimfuzz run`) and through a real `nvim --embed --headless`, and prints
any case where the two disagree on buffer text, cursor position, mode,
or the unnamed register (`"`).

Two oracle traps this driver avoids, both load-bearing for every case
below:

- The starting cursor is placed with `setcursorcharpos()`, not
  `setpos()` / `cursor()`: those leave Vim's "preferred column"
  (`w_curswant`) stale at whatever it was before, so a `j`/`k` in the
  very first keystroke can land on the wrong column even though the
  cursor itself was set correctly.
- Keys are sent one at a time through `nvim_input`, never as one batched
  `nvim_feedkeys()` string: `feedkeys` aborts the rest of its string the
  moment one keystroke errors (e.g. a stray operator with no valid
  motion), silently dropping every keystroke after it — a generated case
  that hits this would otherwise look like a *harness* bug, not a real
  `quadraui-vim` mismatch (or worse, a real mismatch would just not be
  compared at all). The `nvim_get_mode` call after every key is not
  optional either: `nvim_input` only queues the keystroke, so without a
  blocking round trip in between, two keys can race.

Needs `pynvim` (`pip install pynvim`) and an `nvim` binary on `PATH` (or
named with `--nvim`). `.github/workflows/vimfuzz.yml` runs it nightly
against a pinned Neovim; see also `quadraui-vim/README.md`'s
"Differential fuzz harness" section.

Usage:
    cargo build -p quadraui-vimfuzz
    tools/vimfuzz/nvim_compare.py --seed 1 --count 300
    tools/vimfuzz/nvim_compare.py --seed 1 --count 300 --jobs 8
    tools/vimfuzz/nvim_compare.py --cases cases.jsonl   # rerun a saved batch

Every mismatch prints the case as JSON (for `--cases` reruns) and as a
`[[case]]` TOML fixture in the vendored corpus's format, its `expect`
taken from Neovim.

Exit status: 0 if every case matched (or was skipped as unsupported
notation), 1 if any mismatched, 2 on a usage/setup error.
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]

# Mirrors `src/keys.rs`'s own vocabulary — the only notation this tool's
# generator ever produces, and the only notation `nvim_input` needs to
# understand token by token rather than character by character (`<Esc>`
# is one token; a bare `<` is a literal key, escaped below as `<lt>`
# since Neovim's own input notation uses `<` to start every named key).
TOKEN_RE = re.compile(r"<(?:Esc|CR|BS|Tab|Del|lt|Left|Right|Up|Down|Home|End|C-.)>|.")

# `nvim_get_mode()`'s `mode` field, mapped onto the same labels
# `EditorWidget::mode_label` reports (`quadraui-vim/src/engine.rs::Mode::name`).
# Every mode letter this harness's own generator can actually land on is
# listed explicitly; anything else (an operator-pending `no`/`nov`/`noV`,
# which no generated case should leave the engine in — see
# `src/gen.rs`'s own `TEMPLATES` doc) passes through unmapped so a
# mismatch is visible instead of silently coerced to `"Normal"`.
NVIM_MODE_MAP = {
    "n": "Normal",
    "i": "Insert",
    "ic": "Insert",
    "ix": "Insert",
    "R": "Replace",
    "Rc": "Replace",
    "Rx": "Replace",
    "Rv": "Replace",
    "v": "Visual",
    "V": "VisualLine",
    "\x16": "VisualBlock",
}


def tokenize_keys(keys: str) -> list[str]:
    return TOKEN_RE.findall(keys)


def nvim_mode_label(mode_flag: str) -> str:
    return NVIM_MODE_MAP.get(mode_flag, mode_flag)


def vimfuzz_argv(vimfuzz_bin: str | None) -> list[str]:
    if vimfuzz_bin:
        return [vimfuzz_bin]
    return ["cargo", "run", "-q", "-p", "quadraui-vimfuzz", "--bin", "vimfuzz", "--"]


def generate_cases(argv: list[str], seed: int, count: int) -> list[dict]:
    proc = subprocess.run(
        [*argv, "generate", "--seed", str(seed), "--count", str(count)],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        check=True,
    )
    return [json.loads(line) for line in proc.stdout.splitlines() if line.strip()]


def run_ours(argv: list[str], cases: list[dict]) -> list[dict]:
    payload = "\n".join(json.dumps(case) for case in cases) + "\n"
    proc = subprocess.run(
        [*argv, "run"],
        cwd=REPO_ROOT,
        input=payload,
        capture_output=True,
        text=True,
        check=True,
    )
    results = [json.loads(line) for line in proc.stdout.splitlines() if line.strip()]
    if len(results) != len(cases):
        raise RuntimeError(
            f"vimfuzz run returned {len(results)} results for {len(cases)} cases "
            f"(stderr: {proc.stderr[-2000:]})"
        )
    return results


def run_against_nvim(nvim_bin: str, case: dict) -> dict:
    import pynvim

    handle = pynvim.attach(
        "child",
        argv=[nvim_bin, "--embed", "--headless", "-u", "NONE", "-i", "NONE", "-n"],
    )
    try:
        handle.command("set shortmess+=aoOstTWAIcCqFS nomore lines=50 columns=120")
        # Neovim's built-in default mappings survive `-u NONE` (`Y` is
        # `y$`, `&` is `:&&`, Insert `<C-U>`/`<C-W>` add an undo break);
        # quadraui-vim and the vendored corpus follow Vim's unmapped keys.
        handle.command("mapclear | mapclear!")
        # `undolevels` off then on, same as the init file this would
        # otherwise need: the initial buffer contents are the case's
        # starting state, not an edit `u` should ever undo back past.
        handle.options["undolevels"] = -1
        handle.current.buffer[:] = case["lines"]
        handle.options["undolevels"] = 1000
        handle.funcs.setcursorcharpos(case["line"] + 1, case["col"] + 1)
        for token in tokenize_keys(case["keys"]):
            handle.input("<lt>" if token == "<" else token)
            handle.request("nvim_get_mode")
        mode_info = handle.request("nvim_get_mode")
        if mode_info.get("blocking"):
            # A dangling operator/chord this case's keys left unfinished —
            # shouldn't happen for a case this harness's own generator
            # produced (see `src/gen.rs`'s `TEMPLATES` doc), but a
            # hand-written or vendored case might; cancel it rather than
            # hang the comparison.
            handle.input("<C-c>")
            mode_info = handle.request("nvim_get_mode")
        pos = handle.funcs.getcharpos(".")
        regtype = handle.funcs.getregtype('"')
        unnamed = None
        if regtype:
            unnamed = {
                "text": handle.funcs.getreg('"'),
                "linewise": regtype == "V",
            }
        return {
            "label": case["label"],
            "lines": list(handle.current.buffer[:]),
            "line": pos[1] - 1,
            "col": pos[2] - 1,
            "mode": nvim_mode_label(mode_info.get("mode", "")),
            "unnamed": unnamed,
            "error": None,
        }
    except Exception as exc:  # noqa: BLE001 - any nvim-side failure is its own finding
        return {"label": case["label"], "error": f"{type(exc).__name__}: {exc}"}
    finally:
        try:
            handle.close()
        except Exception:  # noqa: BLE001 - best-effort cleanup only
            pass


def _run_against_nvim_pair(args: tuple[str, dict]) -> dict:
    nvim_bin, case = args
    return run_against_nvim(nvim_bin, case)


def run_against_nvim_many(nvim_bin: str, cases: list[dict], jobs: int) -> list[dict]:
    if jobs <= 1:
        return [run_against_nvim(nvim_bin, case) for case in cases]
    with ProcessPoolExecutor(jobs) as pool:
        return list(pool.map(_run_against_nvim_pair, [(nvim_bin, case) for case in cases]))


# Neovim's own buffer representation has no real distinction between "the
# file ends with a newline" and "the last line is empty" — `diw`/`ciw`/`yiw`
# on a truly empty line that is also the buffer's physical last line falls
# back across that line's own leading newline onto the previous line's last
# character (deleting/yanking it and the blank line's break with it)
# instead of treating the empty line as its own empty word the way every
# other empty-line position does (`:h word-motions`'s "an empty line is
# also considered to be a word" doesn't carve out this one spot). Not a
# quadraui-vim motion/operator bug to chase — a known deviation specific to
# this corner of Neovim's own line model.
_IW_IN_EMPTY_LAST_LINE = re.compile(r"^[dcy]iw$")


def is_known_deviation(case: dict) -> bool:
    if not _IW_IN_EMPTY_LAST_LINE.match(case["keys"]):
        return False
    lines = case["lines"]
    return case["col"] == 0 and case["line"] == len(lines) - 1 and lines[case["line"]] == ""


def compare(ours: dict, theirs: dict) -> list[tuple[str, object, object]]:
    if theirs.get("error"):
        return [("nvim error", None, theirs["error"])]
    if ours.get("panicked"):
        return [("panic", ours["panicked"], None)]
    if ours.get("unsupported"):
        return []
    diffs = []
    if ours["lines"] != theirs["lines"]:
        diffs.append(("text", ours["lines"], theirs["lines"]))
    ours_cursor = (ours["line"], ours["col"])
    theirs_cursor = (theirs["line"], theirs["col"])
    if ours_cursor != theirs_cursor:
        diffs.append(("cursor", ours_cursor, theirs_cursor))
    ours_mode = ours["mode"] or "Normal"
    if ours_mode != theirs["mode"]:
        diffs.append(("mode", ours_mode, theirs["mode"]))
    if ours["unnamed"] != theirs["unnamed"]:
        diffs.append(("unnamed register", ours["unnamed"], theirs["unnamed"]))
    return diffs


# `EditorWidget::mode_label`'s labels (the values `NVIM_MODE_MAP` maps
# onto) spelled the way the vendored corpus's `expect.mode` spells them.
CORPUS_MODE_NAMES = {
    "Normal": "normal",
    "Insert": "insert",
    "Replace": "replace",
    "Visual": "visual",
    "VisualLine": "visual_line",
    "VisualBlock": "visual_block",
}


def toml_str(value: str) -> str:
    # A JSON string literal is also a valid TOML basic string: both use
    # `"..."` with `\"`, `\\`, `\n`, `\t` and `\uXXXX` escapes, and
    # `json.dumps` escapes every other control character as `\uXXXX`.
    return json.dumps(value)


def toml_str_list(values: list[str]) -> str:
    return "[" + ", ".join(toml_str(v) for v in values) + "]"


def toml_fixture(case: dict, theirs: dict) -> str:
    """One `[[case]]` fixture whose `expect` is what Neovim did.

    Same shape as the vendored `quadraui-vim/tests/corpus/*.toml` files:
    `lines`/`keys`/`selections` for the starting state, `expect` holding
    Neovim's resulting lines, cursor, mode, and (when Neovim wrote it)
    the unnamed register as `expect.regs`.
    """
    mode = CORPUS_MODE_NAMES.get(theirs["mode"], theirs["mode"])
    out = [
        "[[case]]",
        f"label = {toml_str('vimfuzz:' + case['label'] + ' ' + case['keys'])}",
        f"lines = {toml_str_list(case['lines'])}",
        f"keys = {toml_str(case['keys'])}",
        "",
        "[[case.selections]]",
        f"anchor = {{ line = {case['line']}, col = {case['col']} }}",
        f"head = {{ line = {case['line']}, col = {case['col']} }}",
        "",
        "[case.expect]",
        f"lines = {toml_str_list(theirs['lines'])}",
        f"mode = {toml_str(mode)}",
        "",
        "[[case.expect.selections]]",
        f"anchor = {{ line = {theirs['line']}, col = {theirs['col']} }}",
        f"head = {{ line = {theirs['line']}, col = {theirs['col']} }}",
    ]
    unnamed = theirs.get("unnamed")
    if unnamed is not None:
        kind = "linewise" if unnamed["linewise"] else "charwise"
        out += [
            "",
            "[case.expect.regs]",
            f"'\"' = {{ text = {toml_str(unnamed['text'])}, type = {toml_str(kind)} }}",
        ]
    return "\n".join(out)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--count", type=int, default=200)
    parser.add_argument("--cases", type=Path, help="Rerun a saved JSON-lines batch instead of generating one")
    parser.add_argument("--jobs", type=int, default=4, help="Parallel nvim processes (default 4)")
    parser.add_argument("--nvim", default="nvim", help="nvim binary to compare against")
    parser.add_argument("--vimfuzz-bin", help="Prebuilt vimfuzz binary; defaults to `cargo run -p quadraui-vimfuzz`")
    parser.add_argument("--save-cases", type=Path, help="Write the generated batch to this path for later --cases reruns")
    args = parser.parse_args()

    try:
        import pynvim  # noqa: F401
    except ImportError:
        print("nvim_compare.py: needs pynvim (`pip install pynvim`)", file=sys.stderr)
        return 2

    argv = vimfuzz_argv(args.vimfuzz_bin)

    if args.cases:
        cases = [json.loads(line) for line in args.cases.read_text().splitlines() if line.strip()]
    else:
        cases = generate_cases(argv, args.seed, args.count)
        if args.save_cases:
            args.save_cases.write_text("\n".join(json.dumps(c) for c in cases) + "\n")

    ours = run_ours(argv, cases)
    theirs = run_against_nvim_many(args.nvim, cases, args.jobs)

    mismatches = 0
    skipped = 0
    known = 0
    for case, our_result, their_result in zip(cases, ours, theirs):
        diffs = compare(our_result, their_result)
        if our_result.get("unsupported"):
            skipped += 1
            continue
        if diffs and is_known_deviation(case):
            known += 1
            print(f"=== KNOWN DEVIATION (not a mismatch): {case['label']} ===")
            continue
        if diffs:
            mismatches += 1
            print(f"=== MISMATCH: {case['label']} ===")
            print(f"# ready-to-paste repro case:\n{json.dumps(case)}")
            if not their_result.get("error"):
                print("# ready-to-paste corpus fixture (quadraui-vim/tests/corpus/README.md format):")
                print(toml_fixture(case, their_result))
            for field, want, got in diffs:
                print(f"  {field}: ours={want!r} nvim={got!r}")
            print()

    total = len(cases)
    passed = total - mismatches - skipped - known
    print(
        f"{passed}/{total} matched ({skipped} skipped as unsupported notation, "
        f"{known} known deviations, {mismatches} mismatched)"
    )
    return 1 if mismatches else 0


if __name__ == "__main__":
    raise SystemExit(main())
