#!/usr/bin/env python3
r"""Tests for `.github/workflows/release.yml`'s `cargo publish` re-run tolerance.

Stdlib-only (`unittest`), matching `test_release_decide.py`'s own rationale
for avoiding extra dependencies (no PyYAML parse of the workflow — this
extracts each publish step's `grep -qiE` pattern straight out of the file
text, then runs the real pattern through `bash`/`grep` against cargo's
actual failure text). Run with:

    python3 scripts/test_release_yml_publish_tolerance.py

Each of the three `cargo publish` steps (`quadraui`, `quadraui-binding-core`,
`quadraui-lua`) tolerates exactly two cargo failure messages for its own
crate and version — the older server-side `crate version \`X.Y.Z\` is
already uploaded`, and current cargo's client-side index check `crate
<name>@X.Y.Z already exists on crates.io index` — and fails on anything
else, including the same messages for a different crate or version.
"""
from __future__ import annotations

import re
import subprocess
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
WORKFLOW_PATH = REPO_ROOT / ".github" / "workflows" / "release.yml"

# One entry per `cargo publish` step in `release.yml`, in the order they
# appear in the file.
PUBLISH_STEPS = [
    ("cargo publish", "quadraui"),
    ("cargo publish (quadraui-binding-core)", "quadraui-binding-core"),
    ("cargo publish (quadraui-lua)", "quadraui-lua"),
]


def _extract_grep_pattern(step_name: str, crate: str) -> str:
    """Pull the `grep -qiE "<pattern>"` tolerance check out of `release.yml`.

    Scopes the search to the named step's own `- name:` block so a crate's
    pattern can't accidentally be read from a neighbouring step.
    """
    text = WORKFLOW_PATH.read_text()
    step_marker = f"- name: {step_name}\n"
    start = text.index(step_marker)
    # The step body ends at the next `- name:` line (or job end); this file
    # always has another step after each publish step, so this is safe.
    next_step = text.index("\n      - name:", start + len(step_marker))
    body = text[start:next_step]
    match = re.search(r'grep -qiE "([^"]*)"', body)
    if not match:
        raise AssertionError(
            f"no grep -qiE tolerance check found in the {step_name!r} step"
        )
    return match.group(1)


def _matches(pattern: str, version: str, text: str) -> bool:
    """Whether cargo's `${output}` `text` trips the workflow's own check.

    Runs the pattern through real `bash`+`grep`, with `${VERSION}`
    interpolated exactly as the workflow interpolates it, instead of
    reimplementing the regex in Python.
    """
    script = (
        f'VERSION={version!r}\n'
        f'echo {text!r} | grep -qiE "{pattern}"\n'
    )
    result = subprocess.run(
        ["bash", "-c", script],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    return result.returncode == 0


class PublishToleranceTests(unittest.TestCase):
    def test_workflow_file_exists(self) -> None:
        self.assertTrue(WORKFLOW_PATH.is_file(), WORKFLOW_PATH)

    def test_each_step_tolerates_both_cargo_messages_for_its_own_crate(self) -> None:
        version = "0.13.0"
        for step_name, crate in PUBLISH_STEPS:
            pattern = _extract_grep_pattern(step_name, crate)
            with self.subTest(step=step_name):
                server_side = f"error: crate version `{version}` is already uploaded"
                self.assertTrue(
                    _matches(pattern, version, server_side),
                    f"{step_name}: expected to tolerate {server_side!r}",
                )

                client_side_index = (
                    f"error: crate {crate}@{version} already exists on "
                    "crates.io index"
                )
                self.assertTrue(
                    _matches(pattern, version, client_side_index),
                    f"{step_name}: expected to tolerate {client_side_index!r}",
                )

    def test_each_step_still_fails_unrelated_or_mismatched_errors(self) -> None:
        version = "0.13.0"
        for step_name, crate in PUBLISH_STEPS:
            pattern = _extract_grep_pattern(step_name, crate)
            with self.subTest(step=step_name):
                other_version = "9.9.9"
                wrong_version = (
                    f"error: crate {crate}@{other_version} already exists on "
                    "crates.io index"
                )
                self.assertFalse(
                    _matches(pattern, version, wrong_version),
                    f"{step_name}: must not tolerate a different version's "
                    f"'already exists' message",
                )

                unrelated = (
                    "error: failed to verify package tarball: some file "
                    "already exists in the target directory"
                )
                self.assertFalse(
                    _matches(pattern, version, unrelated),
                    f"{step_name}: must not tolerate an unrelated 'already "
                    f"exists' failure",
                )


if __name__ == "__main__":
    unittest.main()
