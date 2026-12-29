#!/usr/bin/env python3
"""Unit tests for scripts/editor_crate_versions.py, on fixtures only.

No test here touches the network: crates.io is a fixture `Registry`, and
the on-disk cases build a throwaway workspace in a temp dir.

Run: python3 scripts/test_editor_crate_versions.py
"""

from __future__ import annotations

import io
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import editor_crate_versions as ecv  # noqa: E402
from editor_crate_versions import (  # noqa: E402
    LocalCrate,
    PackageSnapshot,
    Registry,
    RegistryUnreachable,
    Requirement,
    check,
)


class FixtureRegistry(Registry):
    def __init__(self, packages: dict[str, dict[str, PackageSnapshot]]):
        self.packages = packages

    def versions(self, name):
        return list(self.packages.get(name, {}))

    def package(self, name, version):
        return self.packages[name][version]


class DownRegistry(Registry):
    def versions(self, name):
        raise RegistryUnreachable("index.crates.io: connection refused")


def snap(src="fn a() {}", deps=None) -> PackageSnapshot:
    return PackageSnapshot({"src/lib.rs": src.encode()}, deps or {})


EDITOR_DEPS = {"dependencies.quadraui-text": {"version": "0.1.3"}}


class CheckTests(unittest.TestCase):
    def test_same_version_same_source_passes(self):
        reg = FixtureRegistry({"quadraui-editor": {"0.1.8": snap(deps=EDITOR_DEPS)}})
        crates = [LocalCrate("quadraui-editor", "0.1.8", snap(deps=EDITOR_DEPS))]
        report = check(crates, [], reg)
        self.assertEqual(report.failures, [])

    def test_same_version_changed_source_fails_naming_next_version(self):
        reg = FixtureRegistry(
            {"quadraui-editor": {"0.1.7": snap(), "0.1.8": snap()}}
        )
        crates = [LocalCrate("quadraui-editor", "0.1.8", snap("fn a() {} fn b() {}"))]
        report = check(crates, [], reg)
        self.assertEqual(len(report.failures), 1)
        msg = report.failures[0]
        self.assertIn("quadraui-editor 0.1.8", msg)
        self.assertIn("src/lib.rs", msg)
        self.assertIn("0.1.9", msg)

    def test_added_source_file_fails(self):
        reg = FixtureRegistry({"quadraui-text": {"0.1.3": snap()}})
        local = snap()
        local.src["src/new.rs"] = b"pub fn n() {}"
        report = check([LocalCrate("quadraui-text", "0.1.3", local)], [], reg)
        self.assertEqual(len(report.failures), 1)
        self.assertIn("src/new.rs", report.failures[0])

    def test_same_version_changed_dependency_requirement_fails(self):
        reg = FixtureRegistry({"quadraui-editor": {"0.1.8": snap(deps=EDITOR_DEPS)}})
        changed = {"dependencies.quadraui-text": {"version": "0.1.4"}}
        crates = [LocalCrate("quadraui-editor", "0.1.8", snap(deps=changed))]
        report = check(crates, [], reg)
        self.assertEqual(len(report.failures), 1)
        self.assertIn("dependencies.quadraui-text", report.failures[0])
        self.assertIn("0.1.9", report.failures[0])

    def test_version_ahead_passes(self):
        reg = FixtureRegistry({"quadraui-editor": {"0.1.8": snap()}})
        crates = [LocalCrate("quadraui-editor", "0.1.9", snap("changed"))]
        report = check(crates, [], reg)
        self.assertEqual(report.failures, [])

    def test_version_behind_published_fails(self):
        reg = FixtureRegistry({"quadraui-editor": {"0.1.8": snap()}})
        crates = [LocalCrate("quadraui-editor", "0.1.6", snap())]
        report = check(crates, [], reg)
        self.assertEqual(len(report.failures), 1)
        self.assertIn("0.1.9", report.failures[0])

    def test_unpublished_crate_passes(self):
        crates = [LocalCrate("quadraui-editor", "0.1.0", snap())]
        self.assertEqual(check(crates, [], FixtureRegistry({})).failures, [])

    def test_dependent_requirement_left_behind_fails(self):
        reg = FixtureRegistry({"quadraui-editor": {"0.1.8": snap()}})
        crates = [LocalCrate("quadraui-editor", "0.1.9", snap("changed"))]
        reqs = [Requirement("quadraui", "quadraui-editor", "0.1.8")]
        report = check(crates, reqs, reg)
        self.assertEqual(len(report.failures), 1)
        msg = report.failures[0]
        self.assertIn("quadraui requires quadraui-editor", msg)
        self.assertIn("0.1.8", msg)
        self.assertIn('"0.1.9"', msg)

    def test_dependent_requirement_raised_passes(self):
        reg = FixtureRegistry({"quadraui-editor": {"0.1.8": snap()}})
        crates = [LocalCrate("quadraui-editor", "0.1.9", snap("changed"))]
        reqs = [
            Requirement("quadraui", "quadraui-editor", "0.1.9"),
            Requirement("quadraui-binding-core", "quadraui-editor", "=0.1.9"),
        ]
        self.assertEqual(check(crates, reqs, reg).failures, [])

    def test_dependent_of_published_version_is_not_checked(self):
        # The tree's version is the published one: no new API exists for
        # an older requirement to miss.
        reg = FixtureRegistry({"quadraui-text": {"0.1.0": snap(), "0.1.3": snap()}})
        crates = [LocalCrate("quadraui-text", "0.1.3", snap())]
        reqs = [Requirement("quadraui", "quadraui-text", "0.1.0")]
        self.assertEqual(check(crates, reqs, reg).failures, [])

    def test_registry_down_is_reported_as_unreachable(self):
        crates = [LocalCrate("quadraui-editor", "0.1.8", snap())]
        with self.assertRaises(RegistryUnreachable):
            check(crates, [], DownRegistry())


class ReqAllowsTests(unittest.TestCase):
    def test_caret_and_bare(self):
        self.assertTrue(ecv.req_allows("0.1.8", "0.1.9"))
        self.assertFalse(ecv.req_allows("0.1.9", "0.1.8"))
        self.assertFalse(ecv.req_allows("^0.1.8", "0.2.0"))
        self.assertTrue(ecv.req_allows("1.2", "1.9.0"))
        self.assertFalse(ecv.req_allows("0.0.3", "0.0.4"))

    def test_other_operators(self):
        self.assertTrue(ecv.req_allows("=0.1.8", "0.1.8"))
        self.assertFalse(ecv.req_allows("=0.1.8", "0.1.9"))
        self.assertTrue(ecv.req_allows("~0.1.2", "0.1.7"))
        self.assertFalse(ecv.req_allows("~0.1.2", "0.2.0"))
        self.assertTrue(ecv.req_allows(">=0.1.5, <0.2", "0.1.6"))
        self.assertFalse(ecv.req_allows(">=0.1.5, <0.2", "0.1.4"))
        self.assertTrue(ecv.req_allows("0.1.*", "0.1.4"))


def write(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)


def crate_bytes(prefix: str, files: dict[str, str]) -> bytes:
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w:gz") as tar:
        for rel, text in files.items():
            data = text.encode()
            info = tarfile.TarInfo(f"{prefix}/{rel}")
            info.size = len(data)
            tar.addfile(info, io.BytesIO(data))
    return buf.getvalue()


class TreeAndCrateTests(unittest.TestCase):
    """The tree loader and `.crate` reader feed `check` the same shape."""

    def make_tree(self, root: Path, editor_version: str, editor_req: str) -> None:
        write(
            root / "Cargo.toml",
            '[workspace]\nmembers = ["quadraui", ' + ", ".join(
                f'"{c}"' for c in ecv.EDITOR_CRATES
            ) + "]\n",
        )
        for c in ecv.EDITOR_CRATES:
            version = editor_version if c == "quadraui-editor" else "0.1.0"
            deps = ""
            if c == "quadraui-editor":
                deps = '\n[dependencies]\nquadraui-text = { version = "0.1.0", path = "../quadraui-text" }\n'
            write(root / c / "Cargo.toml", f'[package]\nname = "{c}"\nversion = "{version}"\n{deps}')
            write(root / c / "src" / "lib.rs", f"// {c}\n")
        write(
            root / "quadraui" / "Cargo.toml",
            '[package]\nname = "quadraui"\nversion = "0.27.0"\n\n[dependencies]\n'
            f'quadraui-editor = {{ version = "{editor_req}", path = "../quadraui-editor" }}\n'
            '\n[dev-dependencies]\nquadraui-vim = { path = "../quadraui-vim" }\n',
        )

    def published_editor(self) -> PackageSnapshot:
        data = crate_bytes(
            "quadraui-editor-0.1.8",
            {
                "Cargo.toml": "# normalized\n",
                "Cargo.toml.orig": '[package]\nname = "quadraui-editor"\nversion = "0.1.8"\n\n'
                '[dependencies]\nquadraui-text = { version = "0.1.0", path = "../quadraui-text" }\n',
                "src/lib.rs": "// quadraui-editor\n",
            },
        )
        return ecv.snapshot_from_crate(data, "quadraui-editor-0.1.8")

    def registry(self) -> FixtureRegistry:
        return FixtureRegistry({"quadraui-editor": {"0.1.8": self.published_editor()}})

    def test_unchanged_tree_matches_published_crate(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            self.make_tree(root, "0.1.8", "0.1.8")
            crates, reqs = ecv.load_tree(root)
            self.assertEqual(check(crates, reqs, self.registry()).failures, [])

    def test_changed_tree_at_published_version_fails(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            self.make_tree(root, "0.1.8", "0.1.8")
            write(root / "quadraui-editor" / "src" / "lib.rs", "pub fn run_command_line() {}\n")
            crates, reqs = ecv.load_tree(root)
            failures = check(crates, reqs, self.registry()).failures
            self.assertEqual(len(failures), 1)
            self.assertIn("quadraui-editor 0.1.8", failures[0])
            self.assertIn("0.1.9", failures[0])

    def test_bump_without_raising_dependent_fails(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            self.make_tree(root, "0.1.9", "0.1.8")
            crates, reqs = ecv.load_tree(root)
            failures = check(crates, reqs, self.registry()).failures
            self.assertEqual(len(failures), 1)
            self.assertIn("quadraui requires quadraui-editor", failures[0])

    def test_bump_with_raised_dependent_passes(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            self.make_tree(root, "0.1.9", "0.1.9")
            crates, reqs = ecv.load_tree(root)
            self.assertEqual(check(crates, reqs, self.registry()).failures, [])

    def test_main_reports_unreachable_with_exit_2(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            self.make_tree(root, "0.1.8", "0.1.8")
            original = ecv.CratesIo
            ecv.CratesIo = DownRegistry
            try:
                err = io.StringIO()
                old = sys.stderr
                sys.stderr = err
                try:
                    status = ecv.main(["--root", str(root)])
                finally:
                    sys.stderr = old
            finally:
                ecv.CratesIo = original
            self.assertEqual(status, 2)
            self.assertIn("could not reach crates.io", err.getvalue())
            self.assertNotIn("bump", err.getvalue())


if __name__ == "__main__":
    unittest.main()
