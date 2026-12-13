#!/usr/bin/env python3
r"""Tests for `.github/workflows/ci.yml`'s `cargo publish --dry-run`
never-published-sibling tolerance (#3392).

Stdlib-only (`unittest`), matching `test_release_yml_publish_tolerance.py`'s
own rationale: extracts each tolerant step's `grep -qE` pattern straight out
of the workflow file text, then runs the real pattern through `bash`/`grep`
against cargo's actual failure text. Run with:

    python3 scripts/test_ci_yml_publish_dry_run_tolerance.py

`quadraui-edit`/`quadraui-vim`/`quadraui-syntax` each path-depend on
`quadraui-text` only; `quadraui-editor` on any of `quadraui-text`/
`quadraui-edit`/`quadraui-vim`/`quadraui-syntax`; `quadraui` on
`quadraui-editor`/`quadraui-text`. Each step tolerates ONLY the exact
"no matching package named `<sibling>` found" cargo emits for one of its own
group siblings never having been published, and fails on anything else —
including the same message for an unrelated package name.
"""
from __future__ import annotations

import re
import subprocess
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
WORKFLOW_PATH = REPO_ROOT / ".github" / "workflows" / "ci.yml"

# One entry per tolerant `cargo publish --dry-run` step in the
# `publish-dry-run` job, in the order they appear in the file, with the
# sibling crate names each step's own tolerance must cover.
TOLERANT_STEPS = [
    ("cargo publish --dry-run (quadraui-edit)", ["quadraui-text"]),
    ("cargo publish --dry-run (quadraui-vim)", ["quadraui-text"]),
    ("cargo publish --dry-run (quadraui-syntax)", ["quadraui-text"]),
    (
        "cargo publish --dry-run (quadraui-editor)",
        ["quadraui-text", "quadraui-edit", "quadraui-vim", "quadraui-syntax"],
    ),
    ("cargo publish --dry-run", ["quadraui-text", "quadraui-editor"]),
]


def _extract_grep_pattern(step_name: str) -> str:
    """Pull the `grep -qE '<pattern>'` tolerance check out of `ci.yml`.

    Scopes the search to the named step's own `- name:` block so a step's
    pattern can't accidentally be read from a neighbouring one. The last
    step (plain `cargo publish --dry-run`, for `quadraui` itself) has no
    distinguishing suffix, so this matches the LAST occurrence of that
    exact marker in the file (the only one in the `publish-dry-run` job).
    """
    text = WORKFLOW_PATH.read_text()
    step_marker = f"- name: {step_name}\n"
    start = text.rindex(step_marker)
    next_step_idx = text.find("\n      - name:", start + len(step_marker))
    end = next_step_idx if next_step_idx != -1 else len(text)
    body = text[start:end]
    match = re.search(r"grep -qE '([^']*)'", body)
    if not match:
        raise AssertionError(
            f"no grep -qE tolerance check found in the {step_name!r} step"
        )
    return match.group(1)


def _matches(pattern: str, text: str) -> bool:
    """Whether cargo's `${output}` `text` trips the workflow's own check."""
    result = subprocess.run(
        ["bash", "-c", f"echo {text!r} | grep -qE '{pattern}'"],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    return result.returncode == 0


def _no_matching_package(name: str) -> str:
    return (
        f"error: failed to prepare local package for uploading\n\n"
        f"Caused by:\n  no matching package named `{name}` found\n"
        f"  location searched: crates.io index\n"
        f"  required by package `whatever v0.1.0`"
    )


class CiYmlPublishDryRunToleranceTests(unittest.TestCase):
    def test_workflow_file_exists(self) -> None:
        self.assertTrue(WORKFLOW_PATH.is_file(), WORKFLOW_PATH)

    def test_each_step_tolerates_each_of_its_own_group_siblings(self) -> None:
        for step_name, siblings in TOLERANT_STEPS:
            pattern = _extract_grep_pattern(step_name)
            with self.subTest(step=step_name):
                for sibling in siblings:
                    text = _no_matching_package(sibling)
                    self.assertTrue(
                        _matches(pattern, text),
                        f"{step_name}: expected to tolerate missing {sibling!r}",
                    )

    def test_each_step_still_fails_an_unrelated_missing_package(self) -> None:
        for step_name, _siblings in TOLERANT_STEPS:
            pattern = _extract_grep_pattern(step_name)
            with self.subTest(step=step_name):
                unrelated = _no_matching_package("some-other-crate")
                self.assertFalse(
                    _matches(pattern, unrelated),
                    f"{step_name}: must not tolerate a missing package "
                    "outside its own group",
                )

    def test_each_step_still_fails_a_differently_shaped_cargo_error(self) -> None:
        for step_name, _siblings in TOLERANT_STEPS:
            pattern = _extract_grep_pattern(step_name)
            with self.subTest(step=step_name):
                # A real version-mismatch failure (the sibling IS published,
                # but not at the pinned version) is phrased differently by
                # cargo and must still fail this step for real.
                version_mismatch = (
                    "error: failed to select a version for the requirement "
                    "`quadraui-text = \"^0.2.0\"`\n"
                    "candidate versions found which didn't match: 0.1.0"
                )
                self.assertFalse(
                    _matches(pattern, version_mismatch),
                    f"{step_name}: must not tolerate a real version-mismatch "
                    "failure",
                )


if __name__ == "__main__":
    unittest.main()
