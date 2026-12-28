#!/usr/bin/env python3
"""Tests for `scripts/backend_loc_ratchet.py` (#2373).

Stdlib-only (`unittest`), same reasoning as the repo's other script tests
(`scripts/test_release_decide.py`, `tools/test_comment_history_lint.py`): no
pytest dependency just to cover one script. Run with:

    python3 scripts/test_backend_loc_ratchet.py
"""
from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import backend_loc_ratchet as ratchet  # noqa: E402


class CountNonTestLinesTest(unittest.TestCase):
    def test_counts_every_line_when_no_test_module(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "a.rs"
            path.write_text("line1\nline2\nline3\n")
            self.assertEqual(ratchet.count_non_test_lines(path), 3)

    def test_stops_counting_at_first_cfg_test(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "a.rs"
            path.write_text("fn f() {}\n\n#[cfg(test)]\nmod tests {\n    // lots more\n}\n")
            self.assertEqual(ratchet.count_non_test_lines(path), 2)

    def test_missing_file_counts_as_zero(self):
        with tempfile.TemporaryDirectory() as tmp:
            self.assertEqual(ratchet.count_non_test_lines(Path(tmp) / "missing.rs"), 0)

    def test_comment_quoting_the_marker_does_not_truncate(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "a.rs"
            path.write_text(
                "fn f() {}\n"
                "// this comment quotes `#[cfg(test)]` but is not the marker\n"
                "fn g() {}\n\n"
                "#[cfg(test)]\n"
                "mod tests {\n"
                "    // lots more\n"
                "}\n"
            )
            self.assertEqual(ratchet.count_non_test_lines(path), 4)

    def test_cfg_test_use_above_production_code_does_not_truncate(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "a.rs"
            path.write_text(
                "#[cfg(test)]\n"
                "use super::test_helpers::make_fixture;\n\n"
                "fn f() {}\n"
                "fn g() {}\n\n"
                "#[cfg(test)]\n"
                "mod tests {\n"
                "    use super::*;\n"
                "}\n"
            )
            self.assertEqual(ratchet.count_non_test_lines(path), 6)

    def test_several_cfg_test_blocks_stop_at_the_mod_tests_block(self):
        # Mirrors the real shape of `tui/backend.rs`: a `#[cfg(test)]`
        # gated helper function, then a `mod tests` block, then a
        # differently-named `#[cfg(test)]` module (e.g. `proptests`) that
        # is not the file-bottom boundary the convention describes and
        # must not move the count past it.
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "a.rs"
            path.write_text(
                "fn f() {}\n\n"
                "#[cfg(test)]\n"
                "pub(crate) fn test_only_helper() {}\n\n"
                "#[cfg(test)]\n"
                "mod tests {\n"
                "    use super::*;\n"
                "}\n\n"
                "#[cfg(test)]\n"
                "mod proptests {\n"
                "    use super::*;\n"
                "}\n"
            )
            self.assertEqual(ratchet.count_non_test_lines(path), 5)


class CountLinesTest(unittest.TestCase):
    def test_counts_lines_across_rust_files_recursively(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "sub").mkdir()
            (root / "a.rs").write_text("line1\nline2\nline3\n")
            (root / "sub" / "b.rs").write_text("line1\nline2\n")
            self.assertEqual(ratchet.count_lines(root), 5)

    def test_ignores_non_rust_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "a.rs").write_text("line1\n")
            (root / "notes.md").write_text("line1\nline2\nline3\n")
            self.assertEqual(ratchet.count_lines(root), 1)

    def test_missing_directory_counts_as_zero(self):
        with tempfile.TemporaryDirectory() as tmp:
            self.assertEqual(ratchet.count_lines(Path(tmp) / "does_not_exist"), 0)

    def test_excludes_lines_at_and_after_cfg_test(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "a.rs").write_text(
                "fn real() {}\n\n#[cfg(test)]\nmod tests {\n    fn t() {}\n}\n"
            )
            self.assertEqual(ratchet.count_lines(root), 2)


class BuildReportTest(unittest.TestCase):
    def test_growth_past_allowance_fails(self):
        counts = {"tui": 150}
        baseline = {"tui": 100}
        any_fail, report = ratchet.build_report(counts, baseline, allowance=40)
        self.assertTrue(any_fail)
        self.assertIn("OVER", report)

    def test_growth_within_allowance_passes(self):
        counts = {"tui": 120}
        baseline = {"tui": 100}
        any_fail, report = ratchet.build_report(counts, baseline, allowance=40)
        self.assertFalse(any_fail)
        self.assertIn("ok", report)

    def test_shrink_fails_and_prints_the_suggested_update(self):
        counts = {"tui": 80}
        baseline = {"tui": 100}
        any_fail, report = ratchet.build_report(counts, baseline, allowance=40)
        self.assertTrue(any_fail)
        self.assertIn("STALE", report)
        self.assertIn("shrink", report)
        self.assertIn("baseline=80", report)

    def test_no_change_passes(self):
        counts = {"tui": 100}
        baseline = {"tui": 100}
        any_fail, report = ratchet.build_report(counts, baseline, allowance=40)
        self.assertFalse(any_fail)

    def test_missing_baseline_entry_is_unthresholded(self):
        counts = {"tui": 999999}
        baseline: dict[str, int] = {}
        any_fail, report = ratchet.build_report(counts, baseline, allowance=40)
        self.assertFalse(any_fail)
        self.assertIn("no baseline", report)

    def test_one_dir_over_does_not_mask_another_dir_ok(self):
        counts = {"tui": 200, "gtk": 100}
        baseline = {"tui": 100, "gtk": 100}
        any_fail, report = ratchet.build_report(counts, baseline, allowance=40)
        self.assertTrue(any_fail)
        lines = {line.split()[0]: line for line in report.splitlines()}
        self.assertIn("OVER", lines["tui"])
        self.assertIn("ok", lines["gtk"])


class ReconcileBaselineTest(unittest.TestCase):
    def test_lowers_shrunk_entry(self):
        counts = {"tui": 80}
        baseline = {"tui": 100}
        self.assertEqual(ratchet.reconcile_baseline(counts, baseline), {"tui": 80})

    def test_leaves_grown_entry_untouched(self):
        counts = {"tui": 150}
        baseline = {"tui": 100}
        self.assertEqual(ratchet.reconcile_baseline(counts, baseline), {"tui": 100})

    def test_leaves_unchanged_entry_untouched(self):
        counts = {"tui": 100}
        baseline = {"tui": 100}
        self.assertEqual(ratchet.reconcile_baseline(counts, baseline), {"tui": 100})

    def test_leaves_unthresholded_dir_untouched(self):
        counts = {"tui": 80, "gtk": 50}
        baseline = {"tui": 100}
        self.assertEqual(ratchet.reconcile_baseline(counts, baseline), {"tui": 80})


class LoadBaselineTest(unittest.TestCase):
    def test_missing_file_is_empty_baseline(self):
        with tempfile.TemporaryDirectory() as tmp:
            missing = Path(tmp) / "does_not_exist.json"
            self.assertEqual(ratchet.load_baseline(missing), {})

    def test_loads_json_mapping(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "baseline.json"
            path.write_text(json.dumps({"tui": 10}))
            self.assertEqual(ratchet.load_baseline(path), {"tui": 10})


class MainExitStatusTest(unittest.TestCase):
    def _make_tree(self, tmp: str, counts: dict[str, int]) -> Path:
        src_root = Path(tmp) / "src"
        for name, n in counts.items():
            d = src_root / name
            d.mkdir(parents=True)
            (d / "mod.rs").write_text("\n".join(f"line{i}" for i in range(n)) + "\n")
        return src_root

    def test_report_only_always_exits_zero_even_when_over(self):
        with tempfile.TemporaryDirectory() as tmp:
            src_root = self._make_tree(tmp, {"tui": 200})
            baseline = Path(tmp) / "baseline.json"
            baseline.write_text(json.dumps({"tui": 100}))
            rc = ratchet.main(
                [
                    "--report-only",
                    "--src-root",
                    str(src_root),
                    "--baseline",
                    str(baseline),
                    "--allowance",
                    "10",
                ]
            )
            self.assertEqual(rc, 0)

    def test_growth_past_allowance_fails_the_gate(self):
        with tempfile.TemporaryDirectory() as tmp:
            src_root = self._make_tree(tmp, {"tui": 200})
            baseline = Path(tmp) / "baseline.json"
            baseline.write_text(json.dumps({"tui": 100}))
            rc = ratchet.main(
                [
                    "--src-root",
                    str(src_root),
                    "--baseline",
                    str(baseline),
                    "--allowance",
                    "10",
                ]
            )
            self.assertEqual(rc, 1)

    def test_shrink_fails_the_gate_until_written(self):
        with tempfile.TemporaryDirectory() as tmp:
            src_root = self._make_tree(tmp, {"tui": 50})
            baseline = Path(tmp) / "baseline.json"
            baseline.write_text(json.dumps({"tui": 100}))
            rc = ratchet.main(
                [
                    "--src-root",
                    str(src_root),
                    "--baseline",
                    str(baseline),
                    "--allowance",
                    "10",
                ]
            )
            self.assertEqual(rc, 1)

    def test_write_lowers_the_baseline_file_and_then_the_gate_passes(self):
        with tempfile.TemporaryDirectory() as tmp:
            src_root = self._make_tree(tmp, {"tui": 50})
            baseline = Path(tmp) / "baseline.json"
            baseline.write_text(json.dumps({"tui": 100}))
            rc = ratchet.main(
                [
                    "--write",
                    "--src-root",
                    str(src_root),
                    "--baseline",
                    str(baseline),
                    "--allowance",
                    "10",
                ]
            )
            self.assertEqual(rc, 0)
            self.assertEqual(json.loads(baseline.read_text()), {"tui": 50})

    def test_write_does_not_touch_a_grown_entry(self):
        with tempfile.TemporaryDirectory() as tmp:
            src_root = self._make_tree(tmp, {"tui": 200})
            baseline = Path(tmp) / "baseline.json"
            baseline.write_text(json.dumps({"tui": 100}))
            rc = ratchet.main(
                [
                    "--write",
                    "--src-root",
                    str(src_root),
                    "--baseline",
                    str(baseline),
                    "--allowance",
                    "10",
                ]
            )
            self.assertEqual(rc, 1)
            self.assertEqual(json.loads(baseline.read_text()), {"tui": 100})

    def test_escape_hatch_raising_the_baseline_passes_the_gate(self):
        # Simulates a PR that legitimately needs to grow a backend directory
        # past the old baseline + allowance: it edits the baseline JSON in
        # the same PR, so the gate passes and the increase is visible in the
        # diff, not silently ignored.
        with tempfile.TemporaryDirectory() as tmp:
            src_root = self._make_tree(tmp, {"tui": 500})
            baseline = Path(tmp) / "baseline.json"
            baseline.write_text(json.dumps({"tui": 100}))

            rc_before = ratchet.main(
                [
                    "--report-only",
                    "--src-root",
                    str(src_root),
                    "--baseline",
                    str(baseline),
                    "--allowance",
                    "10",
                ]
            )
            # Sanity check: --report-only always exits 0, so verify the
            # underlying gate would have failed via a non-report-only run.
            rc_gate_before = ratchet.main(
                [
                    "--src-root",
                    str(src_root),
                    "--baseline",
                    str(baseline),
                    "--allowance",
                    "10",
                ]
            )
            self.assertEqual(rc_before, 0)
            self.assertEqual(rc_gate_before, 1)

            # The escape hatch: raise the baseline itself.
            baseline.write_text(json.dumps({"tui": 500}))
            rc_after = ratchet.main(
                [
                    "--src-root",
                    str(src_root),
                    "--baseline",
                    str(baseline),
                    "--allowance",
                    "10",
                ]
            )
            self.assertEqual(rc_after, 0)

    def test_missing_baseline_file_is_unthresholded(self):
        with tempfile.TemporaryDirectory() as tmp:
            src_root = self._make_tree(tmp, {"tui": 999999})
            missing = Path(tmp) / "does_not_exist.json"
            rc = ratchet.main(["--src-root", str(src_root), "--baseline", str(missing)])
            self.assertEqual(rc, 0)


class BindingCoreRatchetTest(unittest.TestCase):
    def _tree(self, tmp: str, n: int) -> Path:
        d = Path(tmp) / "binding-core-src"
        d.mkdir()
        (d / "lib.rs").write_text("\n".join(f"line{i}" for i in range(n)) + "\n")
        return d

    def _run(self, tmp: str, binding_core_src: Path, baseline: dict[str, int], *extra: str) -> int:
        src_root = Path(tmp) / "src"
        src_root.mkdir(exist_ok=True)
        baseline_file = Path(tmp) / "baseline.json"
        baseline_file.write_text(json.dumps(baseline))
        return ratchet.main(
            [
                *extra,
                "--src-root",
                str(src_root),
                "--binding-core-src",
                str(binding_core_src),
                "--baseline",
                str(baseline_file),
                "--allowance",
                "10",
            ]
        )

    def test_counts_the_binding_core_dir_under_its_own_key(self):
        with tempfile.TemporaryDirectory() as tmp:
            counts = ratchet.current_counts(
                Path(tmp) / "src", binding_core_src=self._tree(tmp, 7)
            )
            self.assertEqual(counts[ratchet.BINDING_CORE_KEY], 7)

    def test_binding_core_growth_past_allowance_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            rc = self._run(tmp, self._tree(tmp, 200), {ratchet.BINDING_CORE_KEY: 100})
            self.assertEqual(rc, 1)

    def test_binding_core_shrink_is_written_down(self):
        with tempfile.TemporaryDirectory() as tmp:
            rc = self._run(tmp, self._tree(tmp, 50), {ratchet.BINDING_CORE_KEY: 100}, "--write")
            self.assertEqual(rc, 0)
            written = json.loads((Path(tmp) / "baseline.json").read_text())
            self.assertEqual(written, {ratchet.BINDING_CORE_KEY: 50})


class PerPrAllowanceTest(unittest.TestCase):
    """The allowance is measured against the PR's base when it is known."""

    def test_growth_within_allowance_of_base_passes_even_past_baseline_limit(self):
        counts = {"tui": 1078}
        baseline = {"tui": 1000}
        any_fail, report = ratchet.build_report(
            counts, baseline, allowance=40, base_counts={"tui": 1038}
        )
        self.assertFalse(any_fail, report)
        self.assertIn("1078", report)

    def test_growth_past_allowance_of_base_fails(self):
        counts = {"tui": 1079}
        baseline = {"tui": 1000}
        any_fail, report = ratchet.build_report(
            counts, baseline, allowance=40, base_counts={"tui": 1038}
        )
        self.assertTrue(any_fail)
        self.assertIn("OVER", report)

    def test_base_below_baseline_keeps_baseline_as_floor(self):
        counts = {"tui": 1041}
        baseline = {"tui": 1000}
        any_fail, _ = ratchet.build_report(
            counts, baseline, allowance=40, base_counts={"tui": 900}
        )
        self.assertTrue(any_fail)

    def test_shrink_below_baseline_still_fails_with_a_base(self):
        any_fail, report = ratchet.build_report(
            {"tui": 990}, {"tui": 1000}, allowance=40, base_counts={"tui": 1030}
        )
        self.assertTrue(any_fail)
        self.assertIn("STALE", report)

    def test_without_base_counts_limit_is_baseline_plus_allowance(self):
        any_fail, _ = ratchet.build_report({"tui": 1041}, {"tui": 1000}, allowance=40)
        self.assertTrue(any_fail)


def _git(repo, *args):
    subprocess.run(
        ["git", "-C", str(repo), *args],
        check=True,
        capture_output=True,
        env={**os.environ, "GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@example.invalid",
             "GIT_COMMITTER_NAME": "t", "GIT_COMMITTER_EMAIL": "t@example.invalid"},
    )


class CountsAtRefTest(unittest.TestCase):
    def _repo(self, tmp):
        repo = Path(tmp) / "repo"
        (repo / "quadraui" / "src" / "tui").mkdir(parents=True)
        (repo / "quadraui-binding-core" / "src").mkdir(parents=True)
        (repo / "quadraui" / "src" / "tui" / "a.rs").write_text("a\nb\nc\n")
        (repo / "quadraui-binding-core" / "src" / "lib.rs").write_text("x\n")
        _git(repo.parent, "init", "-q", str(repo))
        _git(repo, "add", "-A")
        _git(repo, "commit", "-q", "-m", "base")
        return repo

    def test_counts_the_tree_at_the_ref_not_the_working_tree(self):
        with tempfile.TemporaryDirectory() as tmp:
            repo = self._repo(tmp)
            base = subprocess.run(
                ["git", "-C", str(repo), "rev-parse", "HEAD"],
                check=True, capture_output=True, text=True,
            ).stdout.strip()
            (repo / "quadraui" / "src" / "tui" / "a.rs").write_text("a\nb\nc\nd\ne\n")
            got = ratchet.counts_at_ref(
                repo, base, repo / "quadraui" / "src",
                repo / "quadraui-binding-core" / "src",
            )
            self.assertEqual(got["tui"], 3)
            self.assertEqual(got["gtk"], 0)
            self.assertEqual(got[ratchet.BINDING_CORE_KEY], 1)

    def test_unknown_ref_resolves_to_none(self):
        with tempfile.TemporaryDirectory() as tmp:
            repo = self._repo(tmp)
            self.assertIsNone(ratchet.resolve_base_ref(repo, "no-such-ref"))

    def test_src_root_outside_repo_gives_none(self):
        with tempfile.TemporaryDirectory() as tmp:
            repo = self._repo(tmp)
            self.assertIsNone(ratchet.counts_at_ref(repo, "HEAD", Path(tmp) / "elsewhere", None))


if __name__ == "__main__":
    unittest.main()
