#!/usr/bin/env python3
"""Line-count ratchet for `quadraui/src/{tui,macos,win,gtk}` (#2373) and
`quadraui-binding-core/src` (#2979).

Those four directories grew by roughly 4.1k lines in three days while the
consolidation epics' shared engines landed beside them instead of replacing
code inside them. This script is the CI gate that stops that from happening
silently again: it counts each directory's *non-test* `.rs` lines (every
line before the last `#[cfg(test)] mod tests { ... }` block in a file --
matching this repo's "tests live in a `#[cfg(test)] mod tests` at file
bottom" convention, so a growing test module never trips the gate, while
a comment that quotes `#[cfg(test)]`, an early `#[cfg(test)] use ...`, or
a differently-named `#[cfg(test)]` module never truncates the count) and
compares the count against a committed baseline
(`scripts/backend_loc_baseline.json`), the same ratchet shape as
`tools/comment_history_lint.py`'s per-module thresholds.

`quadraui-binding-core/src` is ratcheted the same way under its own
baseline key, so the binding layer's size can only move toward the
"bindings are thin" target as widget logic moves into `quadraui` itself.

A directory fails when it grows *past its baseline by more than a small
allowance* (`--allowance`, default below) -- a one- or two-line diff doesn't
trip it. Growing past the allowance needs an explicit baseline bump in the
same PR (edit `scripts/backend_loc_baseline.json`), so the increase is a
visible line in the diff instead of something this script papers over.

The allowance is per PR: when the PR's base is known (`--base-ref`, or
auto-detected as the merge base with `origin/develop`), a directory's limit
is `max(baseline, count at the base) + allowance`. Small PRs that each stay
inside the allowance therefore don't add up to a limit that the next PR
trips over with a one-line change. With no base available the limit falls
back to `baseline + allowance`.

A directory that *shrinks* below its committed baseline also fails -- the
ratchet only ever tightens, so a shrink is never silently left for the
baseline to coast above reality. `--write` is the fix: it lowers every
shrunk entry in the baseline file to the current count (never raises a
grown one -- that still needs the manual escape hatch above) so the
lowered baseline can be committed in the same PR.

Usage:
    scripts/backend_loc_ratchet.py                      # report + exit 1 on any dir over/under its baseline
    scripts/backend_loc_ratchet.py --report-only         # report, always exit 0
    scripts/backend_loc_ratchet.py --write                # lower shrunk entries in the baseline file, then report
    scripts/backend_loc_ratchet.py --baseline FILE        # override the default baseline file
    scripts/backend_loc_ratchet.py --allowance N          # override the default per-dir allowance
    scripts/backend_loc_ratchet.py --base-ref REF         # measure per-PR growth against REF (default: merge base with origin/develop)
    scripts/backend_loc_ratchet.py --no-base-ref          # ignore the PR's base; limit is baseline + allowance
    scripts/backend_loc_ratchet.py --src-root DIR         # override `quadraui/src` (tests only)
    scripts/backend_loc_ratchet.py --binding-core-src DIR # override `quadraui-binding-core/src` (tests only)

Run from anywhere; paths are resolved relative to this script's location
unless `--src-root`/`--baseline` are given explicitly.
"""
from __future__ import annotations

import argparse
import json
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_BASELINE_FILE = Path(__file__).resolve().parent / "backend_loc_baseline.json"
DEFAULT_SRC_ROOT = REPO_ROOT / "quadraui" / "src"
DEFAULT_BINDING_CORE_SRC = REPO_ROOT / "quadraui-binding-core" / "src"

# The baseline key `quadraui-binding-core/src`'s count is reported and
# ratcheted under.
BINDING_CORE_KEY = "quadraui-binding-core/src"

# The four per-backend directories #2373 is ratcheting. Mirrors the module
# table `tools/comment_history_lint.py` already uses for the same
# directories, minus `compose`/`primitives`, which aren't backend-specific.
BACKEND_DIRS = ("tui", "macos", "win", "gtk")

# Small per-PR wiggle room so the gate isn't tripped by an incidental
# one-line fix inside a backend directory. A real feature is expected to
# cross this within a file or two -- at that point the escape hatch (bump
# the baseline JSON) is the intended path, not raising this constant.
DEFAULT_ALLOWANCE = 40

# The branch PRs target. Its merge base with HEAD is the default `--base-ref`.
DEFAULT_BASE_BRANCH = "origin/develop"


def _is_comment_line(stripped: str) -> bool:
    return stripped.startswith("//")


def _gates_the_tests_mod(stripped: str) -> bool:
    """Whether a stripped line is the `mod tests` declaration (bare, `pub`
    or `pub(crate)`) that `#[cfg(test)]` gates under this repo's own
    convention. Deliberately narrower than "any `mod`": a backend file can
    carry other, differently-named `#[cfg(test)]` modules (`proptests`,
    `run_config_tests`, ...) alongside or after the real `mod tests` --
    those aren't the file-bottom boundary the convention describes, so
    they must not move it."""
    return stripped in ("mod tests {", "mod tests;") or stripped.startswith(
        ("mod tests {", "pub mod tests {", "pub(crate) mod tests {")
    )


def _find_test_mod_boundary(lines: list[str]) -> int | None:
    """Index of the attribute line that starts the *last* top-level
    `#[cfg(test)] mod tests { ... }` block in `lines`, or `None` if there
    is no such block.

    A plain brace-depth scan, skipping `//` comment lines entirely (so a
    comment that merely quotes the literal `#[cfg(test)]` text is never
    mistaken for the marker) and only treating a `#[cfg(test)]` attribute
    as a boundary candidate when the next non-blank, non-comment line
    declares `mod tests` specifically (so a `#[cfg(test)] use ...` import
    near the top of a file, or a differently-named `#[cfg(test)]` module,
    never truncates the count). Scanning the whole file and keeping the
    last match -- rather than stopping at the first -- handles a file with
    several `#[cfg(test)]` blocks, matching this repo's convention that
    the real test module sits at the bottom of the file."""
    boundary = None
    depth = 0
    n = len(lines)
    i = 0
    while i < n:
        stripped = lines[i].strip()
        if _is_comment_line(stripped):
            i += 1
            continue
        if depth == 0 and stripped == "#[cfg(test)]":
            j = i + 1
            while j < n and (lines[j].strip() == "" or _is_comment_line(lines[j].strip())):
                j += 1
            if j < n and _gates_the_tests_mod(lines[j].strip()):
                boundary = i
        depth += lines[i].count("{") - lines[i].count("}")
        i += 1
    return boundary


def count_non_test_lines(path: Path) -> int:
    """Lines in `path` before the *last* `#[cfg(test)] mod tests { ... }`
    block, or all of them if it has none. Tests live in a `#[cfg(test)]
    mod tests` block at file bottom (this repo's own code-style
    convention); finding that trailing module boundary -- rather than the
    first line that merely mentions `#[cfg(test)]` -- is what keeps a
    comment quoting the marker, an early `#[cfg(test)] use ...`, or an
    unrelated `#[cfg(test)]` module with a different name, from
    truncating the count."""
    try:
        lines = path.read_text(encoding="utf-8", errors="replace").splitlines()
    except OSError:
        return 0
    boundary = _find_test_mod_boundary(lines)
    return len(lines) if boundary is None else boundary


def count_lines(directory: Path) -> int:
    """Total non-test line count across every `.rs` file under `directory`."""
    if not directory.is_dir():
        return 0
    total = 0
    for path in sorted(directory.rglob("*.rs")):
        total += count_non_test_lines(path)
    return total


def current_counts(
    src_root: Path,
    dirs: tuple[str, ...] = BACKEND_DIRS,
    binding_core_src: Path | None = None,
) -> dict[str, int]:
    counts = {d: count_lines(src_root / d) for d in dirs}
    if binding_core_src is not None:
        counts[BINDING_CORE_KEY] = count_lines(binding_core_src)
    return counts


def load_baseline(path: Path) -> dict[str, int]:
    if not path.exists():
        return {}
    return json.loads(path.read_text())


def build_report(
    counts: dict[str, int],
    baseline: dict[str, int],
    allowance: int,
    base_counts: dict[str, int] | None = None,
) -> tuple[bool, str]:
    """Returns (any_fail, report_text). A directory fails the gate either by
    growing past its limit (needs a manual baseline bump) or by shrinking
    below `baseline` (needs `--write` to lower the baseline) -- the ratchet
    only ever tightens, never coasts above reality.

    The limit is `baseline + allowance`, or `max(baseline, base count) +
    allowance` when `base_counts` gives the directory's count at the PR's
    base, so the allowance applies to each PR's own growth."""
    all_dirs = sorted(set(counts) | set(baseline))
    name_width = max((len(d) for d in all_dirs), default=len("dir"))
    name_width = max(name_width, len("dir"))
    lines = [
        f"{'dir':<{name_width}}  {'lines':>7}  {'baseline':>8}  {'limit':>7}  status"
    ]
    any_fail = False
    for d in all_dirs:
        count = counts.get(d, 0)
        base = baseline.get(d)
        if base is None:
            status = "(no baseline)"
            base_cell = "—"
            limit_cell = "—"
        else:
            floor = base
            if base_counts is not None and d in base_counts:
                floor = max(base, base_counts[d])
            limit = floor + allowance
            base_cell = str(base)
            limit_cell = str(limit)
            if count > limit:
                status = "OVER"
                any_fail = True
            elif count < base:
                status = f"STALE (shrink: run --write, commit baseline={count})"
                any_fail = True
            else:
                status = "ok"
        lines.append(
            f"{d:<{name_width}}  {count:>7}  {base_cell:>8}  {limit_cell:>7}  {status}"
        )
    return any_fail, "\n".join(lines)


def reconcile_baseline(counts: dict[str, int], baseline: dict[str, int]) -> dict[str, int]:
    """The baseline with every shrunk entry lowered to its current count.
    An entry whose count *grew* past its baseline is left untouched -- that
    direction always needs the manual escape hatch (editing the baseline
    file by hand), never an automatic write. An entry with no baseline
    (unthresholded) is also left untouched -- `--write` only ever tightens
    an existing ratchet, it doesn't start new ones."""
    updated = dict(baseline)
    for d, base in baseline.items():
        count = counts.get(d)
        if count is not None and count < base:
            updated[d] = count
    return updated


def _git(repo: Path, *args: str) -> str | None:
    try:
        out = subprocess.run(
            ["git", "-C", str(repo), *args],
            check=True,
            capture_output=True,
            text=True,
        )
    except (OSError, subprocess.CalledProcessError):
        return None
    return out.stdout.strip()


def resolve_base_ref(repo: Path, base_ref: str | None) -> str | None:
    """The commit to measure per-PR growth against: `base_ref` itself when
    given, otherwise the merge base of HEAD with `DEFAULT_BASE_BRANCH`.
    `None` when git or the ref is unavailable (a source snapshot, a shallow
    clone without the base fetched)."""
    if base_ref:
        return _git(repo, "rev-parse", "--verify", "--quiet", f"{base_ref}^{{commit}}")
    return _git(repo, "merge-base", "HEAD", DEFAULT_BASE_BRANCH)


def counts_at_ref(
    repo: Path,
    ref: str,
    src_root: Path,
    binding_core_src: Path | None,
    dirs: tuple[str, ...] = BACKEND_DIRS,
) -> dict[str, int] | None:
    """`current_counts` for the tree at `ref`, read with `git archive` into a
    scratch directory. `None` if the archive can't be produced."""
    try:
        rel_src = src_root.resolve().relative_to(repo.resolve())
        rel_bc = (
            binding_core_src.resolve().relative_to(repo.resolve())
            if binding_core_src is not None
            else None
        )
    except ValueError:
        return None
    paths = [str(rel_src / d) for d in dirs]
    if rel_bc is not None:
        paths.append(str(rel_bc))
    with tempfile.TemporaryDirectory() as tmp:
        tar_path = Path(tmp) / "base.tar"
        listed = _git(repo, "ls-tree", "-d", "--name-only", ref, "--", *paths)
        if listed is None:
            return None
        present = [p for p in paths if p in listed.splitlines()]
        out_dir = Path(tmp) / "tree"
        out_dir.mkdir()
        if present:
            if _git(repo, "archive", "--format=tar", "-o", str(tar_path), ref, "--", *present) is None:
                return None
            with tarfile.open(tar_path) as tar:
                tar.extractall(out_dir, filter="data")
        return current_counts(
            out_dir / rel_src,
            dirs,
            binding_core_src=(out_dir / rel_bc) if rel_bc is not None else None,
        )


def write_baseline(path: Path, baseline: dict[str, int]) -> None:
    path.write_text(json.dumps(baseline, indent=2, sort_keys=True) + "\n")


def parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Fail when a per-backend src directory grows past its committed baseline (#2373)."
    )
    parser.add_argument(
        "--baseline",
        type=Path,
        default=DEFAULT_BASELINE_FILE,
        metavar="FILE",
        help="JSON file mapping backend dir name -> baseline line count (default: %(default)s).",
    )
    parser.add_argument(
        "--src-root",
        type=Path,
        default=DEFAULT_SRC_ROOT,
        metavar="DIR",
        help="Directory containing the backend subdirectories (default: %(default)s).",
    )
    parser.add_argument(
        "--binding-core-src",
        type=Path,
        default=DEFAULT_BINDING_CORE_SRC,
        metavar="DIR",
        help=f"Directory counted under the {BINDING_CORE_KEY!r} key (default: %(default)s).",
    )
    parser.add_argument(
        "--allowance",
        type=int,
        default=DEFAULT_ALLOWANCE,
        metavar="N",
        help="Lines a directory may exceed its baseline by before failing (default: %(default)s).",
    )
    parser.add_argument(
        "--base-ref",
        metavar="REF",
        default=None,
        help=(
            "Commit the PR is based on; each directory may grow by the "
            "allowance relative to its count there. Default: the merge base "
            f"of HEAD with {DEFAULT_BASE_BRANCH}, when it resolves."
        ),
    )
    parser.add_argument(
        "--no-base-ref",
        action="store_true",
        help="Ignore the PR's base: every directory's limit is baseline + allowance.",
    )
    parser.add_argument(
        "--report-only",
        action="store_true",
        help="Print the report but always exit 0 (ignore the ratchet).",
    )
    parser.add_argument(
        "--write",
        action="store_true",
        help=(
            "Lower every shrunk entry in the baseline file to its current "
            "count before reporting (never raises a grown entry -- that "
            "still needs a manual edit). Commit the updated baseline file "
            "after running this."
        ),
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(sys.argv[1:] if argv is None else argv)
    baseline = load_baseline(args.baseline)
    counts = current_counts(args.src_root, binding_core_src=args.binding_core_src)

    if args.write:
        new_baseline = reconcile_baseline(counts, baseline)
        lowered = {d: new_baseline[d] for d in baseline if new_baseline[d] != baseline[d]}
        if lowered:
            write_baseline(args.baseline, new_baseline)
            for d, new_count in sorted(lowered.items()):
                print(f"--write: lowered {d} baseline {baseline[d]} -> {new_count}")
        else:
            print("--write: no shrunk directory found, baseline unchanged")
        baseline = new_baseline
        print()

    base_counts = None
    base_note = "no PR base: limit is baseline + allowance"
    if not args.no_base_ref:
        base_sha = resolve_base_ref(REPO_ROOT, args.base_ref)
        if base_sha is not None:
            base_counts = counts_at_ref(
                REPO_ROOT, base_sha, args.src_root, args.binding_core_src
            )
        if base_counts is not None:
            base_note = f"PR base {base_sha[:12]}: limit is max(baseline, count at base) + allowance"
        elif args.base_ref:
            print(f"error: --base-ref {args.base_ref!r} could not be read", file=sys.stderr)
            return 2

    any_fail, report = build_report(counts, baseline, args.allowance, base_counts)
    print(report)
    print(f"\nallowance: {args.allowance} line(s) of growth per PR before a directory fails")
    print(base_note)
    if args.report_only:
        return 0
    return 1 if any_fail else 0


if __name__ == "__main__":
    sys.exit(main())
