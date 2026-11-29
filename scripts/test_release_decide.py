#!/usr/bin/env python3
"""Tests for `scripts/release_decide.py`'s decision branches (#1368).

Stdlib-only (`unittest`), matching `tools/test_example_coverage.py`'s own
rationale for avoiding a pytest dependency. Run with:

    python3 scripts/test_release_decide.py

Covers the three branches `.github/workflows/release.yml` relies on:

  - tag already exists on the remote -> no-op (`decide` prints
    `decision=noop`)
  - tag missing + a non-empty `## [X.Y.Z]` CHANGELOG.md section -> publish
    (`decide` prints `decision=publish`, `notes` extracts the section)
  - tag missing + no/empty CHANGELOG.md section -> `notes` fails (exit 1),
    before any tag is created or anything published

Plus `check-lock`, the `Cargo.lock`-vs-`quadraui/Cargo.toml` version guard
both `ci.yml`'s `lockfile-check` job and `release.yml`'s `check` job run,
and `check-binding-versions`, the binding-minor-tracks-crate-minor guard
`ci.yml`'s `changelog-version-check` job runs (#2360).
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
import release_decide  # noqa: E402


def _hermetic_git_env() -> dict[str, str]:
    """Environment for subprocess git calls that ignores ambient git config.

    `GIT_CONFIG_GLOBAL=/dev/null` and `GIT_CONFIG_SYSTEM=/dev/null` stop an
    ambient `commit.gpgsign = true` or `core.hooksPath` pointing at this
    repo's `.githooks/` from reaching into the throwaway temp repos these
    tests create, which would otherwise break `git commit` under
    `check=True` on a machine where either is set globally.
    """
    env = dict(os.environ)
    env["GIT_CONFIG_GLOBAL"] = "/dev/null"
    env["GIT_CONFIG_SYSTEM"] = "/dev/null"
    return env


def run_git(args: list[str], cwd: Path) -> subprocess.CompletedProcess:
    return subprocess.run(
        ["git", *args],
        cwd=cwd,
        capture_output=True,
        text=True,
        check=True,
        env=_hermetic_git_env(),
    )


class TempRemoteRepo:
    """A bare "remote" repo plus a clone that pushes tags to it.

    `git ls-remote` needs a real remote to query — a bare repo on local disk
    is the cheapest stand-in that still exercises the actual network-facing
    code path (`release_decide.tag_exists` never special-cases "local" vs.
    "remote", it always shells out to `git ls-remote`).
    """

    def __init__(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.root = Path(self._tmp.name)
        self.remote = self.root / "remote.git"
        self.clone = self.root / "clone"
        run_git(["init", "-q", "--bare", "-b", "main", str(self.remote)], self.root)
        run_git(["clone", "-q", str(self.remote), str(self.clone)], self.root)
        run_git(["config", "user.email", "test@example.com"], self.clone)
        run_git(["config", "user.name", "Test"], self.clone)
        (self.clone / "README.md").write_text("placeholder\n")
        run_git(["add", "-A"], self.clone)
        run_git(["commit", "-q", "-m", "init"], self.clone)
        run_git(["push", "-q", "origin", "main"], self.clone)

    def __enter__(self) -> "TempRemoteRepo":
        return self

    def __exit__(self, *exc) -> None:
        self._tmp.cleanup()

    def push_tag(self, tag: str) -> None:
        run_git(["tag", tag], self.clone)
        run_git(["push", "-q", "origin", tag], self.clone)


class TagExistsTests(unittest.TestCase):
    def test_tag_missing_on_remote(self):
        with TempRemoteRepo() as repo:
            self.assertFalse(release_decide.tag_exists("origin", "v9.9.9", repo.clone))

    def test_tag_present_on_remote(self):
        with TempRemoteRepo() as repo:
            repo.push_tag("v0.1.1")
            self.assertTrue(release_decide.tag_exists("origin", "v0.1.1", repo.clone))


class DecideCommandTests(unittest.TestCase):
    def test_decide_noop_when_tag_exists(self):
        with TempRemoteRepo() as repo:
            repo.push_tag("v0.1.1")
            result = subprocess.run(
                [
                    sys.executable,
                    str(Path(release_decide.__file__)),
                    "decide",
                    "--version",
                    "0.1.1",
                    "--repo-dir",
                    str(repo.clone),
                ],
                capture_output=True,
                text=True,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("decision=noop", result.stdout)

    def test_decide_publish_when_tag_missing(self):
        with TempRemoteRepo() as repo:
            result = subprocess.run(
                [
                    sys.executable,
                    str(Path(release_decide.__file__)),
                    "decide",
                    "--version",
                    "0.2.0",
                    "--repo-dir",
                    str(repo.clone),
                ],
                capture_output=True,
                text=True,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("decision=publish", result.stdout)

    def test_decide_writes_github_output_file(self):
        # `release.yml` reads `steps.decide.outputs.{decision,tag}` from
        # `$GITHUB_OUTPUT`, not from stdout — this is the code path the
        # workflow's `if: needs.check.outputs.decision == 'publish'` gate
        # (and the `publish` job's `tag` input) actually depend on.
        with TempRemoteRepo() as repo:
            output_path = repo.root / "github_output.txt"
            output_path.write_text("")
            env = dict(os.environ)
            env["GITHUB_OUTPUT"] = str(output_path)
            result = subprocess.run(
                [
                    sys.executable,
                    str(Path(release_decide.__file__)),
                    "decide",
                    "--version",
                    "0.2.0",
                    "--repo-dir",
                    str(repo.clone),
                ],
                capture_output=True,
                text=True,
                env=env,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            contents = output_path.read_text()
            self.assertIn("decision=publish", contents)
            self.assertIn("tag=v0.2.0", contents)


class LockFixtureRepo:
    """A `quadraui/Cargo.toml` + `Cargo.lock` pair for `check-lock` tests.

    Only those two files, written directly: `check-lock` compares the
    version each one declares and never shells out to cargo or git, so a
    fixture that invoked `cargo generate-lockfile` would add a toolchain
    dependency (and, for a crate with real dependencies, a registry-cache
    one) that the command under test does not have.
    """

    MANIFEST = '[package]\nname = "quadraui"\nversion = "{version}"\nedition = "2021"\n'
    LOCK = (
        'version = 4\n\n'
        '[[package]]\nname = "arboard"\nversion = "3.4.0"\n\n'
        '[[package]]\nname = "quadraui"\nversion = "{version}"\n'
        'dependencies = [\n "arboard",\n]\n'
    )

    def __init__(self, manifest_version: str = "0.1.0", lock_version: str = "0.1.0"):
        self._tmp = tempfile.TemporaryDirectory()
        self.root = Path(self._tmp.name)
        (self.root / "quadraui").mkdir(parents=True)
        self.write_manifest(manifest_version)
        self.write_lock(lock_version)

    def write_manifest(self, version: str) -> None:
        (self.root / "quadraui" / "Cargo.toml").write_text(
            self.MANIFEST.format(version=version), encoding="utf-8"
        )

    def write_lock(self, version: str) -> None:
        (self.root / "Cargo.lock").write_text(
            self.LOCK.format(version=version), encoding="utf-8"
        )

    def __enter__(self) -> "LockFixtureRepo":
        return self

    def __exit__(self, *exc) -> None:
        self._tmp.cleanup()


def run_check_lock(repo_dir: Path, env: dict[str, str] | None = None):
    return subprocess.run(
        [
            sys.executable,
            str(Path(release_decide.__file__)),
            "check-lock",
            "--repo-dir",
            str(repo_dir),
        ],
        capture_output=True,
        text=True,
        env=env,
    )


class CheckLockCommandTests(unittest.TestCase):
    def test_passes_when_lock_matches_cargo_toml(self):
        with LockFixtureRepo() as repo:
            result = run_check_lock(repo.root)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("matches", result.stdout)
            self.assertIn("0.1.0", result.stdout)

    def test_fails_when_version_bumped_without_lock_update(self):
        """The mistake this guards: a hand-edited version bump that skipped
        `scripts/release.py prepare`, so `Cargo.lock` still pins the old one.
        """
        with LockFixtureRepo(manifest_version="0.2.0", lock_version="0.1.0") as repo:
            result = run_check_lock(repo.root)
            self.assertEqual(result.returncode, 1)
            self.assertIn("stale", result.stderr)
            self.assertIn("0.2.0", result.stderr)
            self.assertIn("0.1.0", result.stderr)
            self.assertIn("release.py prepare", result.stderr)

    def test_passes_after_lock_refresh(self):
        with LockFixtureRepo(manifest_version="0.2.0", lock_version="0.1.0") as repo:
            repo.write_lock("0.2.0")
            result = run_check_lock(repo.root)
            self.assertEqual(result.returncode, 0, result.stderr)

    def test_fails_when_lock_has_no_quadraui_entry(self):
        with LockFixtureRepo() as repo:
            (repo.root / "Cargo.lock").write_text(
                'version = 4\n\n[[package]]\nname = "arboard"\nversion = "3.4.0"\n',
                encoding="utf-8",
            )
            result = run_check_lock(repo.root)
            self.assertEqual(result.returncode, 1)
            self.assertIn("quadraui", result.stderr)

    def test_fails_when_lock_is_missing(self):
        with LockFixtureRepo() as repo:
            (repo.root / "Cargo.lock").unlink()
            result = run_check_lock(repo.root)
            self.assertEqual(result.returncode, 1)
            self.assertIn("does not exist", result.stderr)

    def test_needs_neither_cargo_nor_git_on_path(self):
        """Runs with an empty `PATH`, the floor of what CI provides.

        `check-lock` runs in checkout-only jobs with no Rust toolchain and
        no populated registry cache, so it must reach its verdict from the
        two files alone.
        """
        with LockFixtureRepo(manifest_version="0.2.0", lock_version="0.1.0") as repo:
            env = dict(os.environ)
            env["PATH"] = ""
            result = run_check_lock(repo.root, env=env)
            self.assertEqual(result.returncode, 1)
            self.assertIn("stale", result.stderr)


class LockVersionParsingTests(unittest.TestCase):
    def test_manifest_version_reads_the_package_table_version(self):
        self.assertEqual(
            release_decide.manifest_version(
                '[package]\nname = "quadraui"\nversion = "0.3.1"\n\n'
                '[dependencies.ratatui]\nversion = "0.30"\n'
            ),
            "0.3.1",
        )

    def test_manifest_version_is_none_without_a_version_line(self):
        self.assertIsNone(
            release_decide.manifest_version('[package]\nname = "quadraui"\n')
        )

    def test_locked_version_picks_the_named_package(self):
        lock = (
            '[[package]]\nname = "ratatui"\nversion = "0.30.0"\n\n'
            '[[package]]\nname = "quadraui"\nversion = "0.1.6"\n'
        )
        self.assertEqual(release_decide.locked_version(lock, "quadraui"), "0.1.6")
        self.assertEqual(release_decide.locked_version(lock, "ratatui"), "0.30.0")

    def test_locked_version_ignores_a_dependency_list_mention(self):
        lock = (
            '[[package]]\nname = "kubeui"\nversion = "0.0.0"\n'
            'dependencies = [\n "quadraui",\n]\n'
        )
        self.assertIsNone(release_decide.locked_version(lock, "quadraui"))


def run_version(repo_dir: Path, env: dict[str, str] | None = None):
    return subprocess.run(
        [
            sys.executable,
            str(Path(release_decide.__file__)),
            "version",
            "--repo-dir",
            str(repo_dir),
        ],
        capture_output=True,
        text=True,
        env=env,
    )


class VersionCommandTests(unittest.TestCase):
    def test_prints_the_manifest_version(self):
        with LockFixtureRepo(manifest_version="0.1.7") as repo:
            result = run_version(repo.root)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("version=0.1.7", result.stdout)

    def test_writes_github_output_file(self):
        with LockFixtureRepo(manifest_version="0.1.7") as repo:
            output_path = repo.root / "github_output.txt"
            output_path.write_text("")
            env = dict(os.environ)
            env["GITHUB_OUTPUT"] = str(output_path)
            result = run_version(repo.root, env=env)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("version=0.1.7", output_path.read_text())

    def test_fails_when_manifest_is_missing(self):
        with LockFixtureRepo() as repo:
            (repo.root / "quadraui" / "Cargo.toml").unlink()
            result = run_version(repo.root)
            self.assertEqual(result.returncode, 1)
            self.assertIn("does not exist", result.stderr)

    def test_fails_when_version_is_malformed(self):
        with LockFixtureRepo() as repo:
            repo.write_manifest("not-a-version")
            result = run_version(repo.root)
            self.assertEqual(result.returncode, 1)
            self.assertIn("no valid", result.stderr)

    def test_needs_neither_cargo_nor_git_on_path(self):
        """Matches `check-lock`'s own floor: no toolchain, no registry cache."""
        with LockFixtureRepo(manifest_version="0.1.7") as repo:
            env = dict(os.environ)
            env["PATH"] = ""
            result = run_version(repo.root, env=env)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("version=0.1.7", result.stdout)


class BindingVersionFixtureRepo:
    """The crate manifest + five binding manifests `check-binding-versions`
    reads, written directly — the same "only the files the command under
    test touches" shape `LockFixtureRepo` uses.

    Defaults are mutually agreeing (crate minor 10, every binding minor 10,
    patches all different from the crate's own 0.10.1 to prove patch
    independence is not itself a failure).
    """

    def __init__(
        self,
        crate: str = "0.10.1",
        py_pyproject: str = "0.10.3",
        py_cargo: str = "0.10.3",
        binding_core: str = "0.10.0",
        lua: str = "0.10.4",
        node: str = "0.10.2",
    ) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.root = Path(self._tmp.name)
        for rel_dir in (
            "quadraui",
            "quadraui-py",
            "quadraui-binding-core",
            "quadraui-lua",
            "quadraui-node",
        ):
            (self.root / rel_dir).mkdir(parents=True)
        self.write_crate(crate)
        self.write_py_pyproject(py_pyproject)
        self.write_py_cargo(py_cargo)
        self.write_binding_core(binding_core)
        self.write_lua(lua)
        self.write_node(node)

    def write_crate(self, version: str) -> None:
        (self.root / "quadraui" / "Cargo.toml").write_text(
            f'[package]\nname = "quadraui"\nversion = "{version}"\n',
            encoding="utf-8",
        )

    def write_py_pyproject(self, version: str) -> None:
        (self.root / "quadraui-py" / "pyproject.toml").write_text(
            f'[project]\nname = "quadraui"\nversion = "{version}"\n',
            encoding="utf-8",
        )

    def write_py_cargo(self, version: str) -> None:
        (self.root / "quadraui-py" / "Cargo.toml").write_text(
            f'[package]\nname = "quadraui-py"\nversion = "{version}"\n',
            encoding="utf-8",
        )

    def write_binding_core(
        self, version: str, *, dep_version: str | None = None
    ) -> None:
        """Write `quadraui-binding-core/Cargo.toml`, including the
        `quadraui` path dependency's own `version` requirement (mirrors the
        real manifest: this crate also publishes to crates.io, so its
        `quadraui` dependency can't be a bare `path` with no `version`).
        Defaults that requirement's minor to `version`'s own minor, same as
        `[package] version`, since the two should agree unless a test is
        deliberately exercising drift between them.
        """
        resolved_dep_version = (
            dep_version
            if dep_version is not None
            else ".".join(version.split(".")[:2])
        )
        (self.root / "quadraui-binding-core" / "Cargo.toml").write_text(
            "[package]\n"
            'name = "quadraui-binding-core"\n'
            f'version = "{version}"\n'
            "\n[dependencies]\n"
            f'quadraui = {{ path = "../quadraui", version = "{resolved_dep_version}" }}\n',
            encoding="utf-8",
        )

    def write_lua(
        self,
        version: str,
        *,
        quadraui_dep_version: str | None = None,
        binding_core_dep_version: str | None = None,
    ) -> None:
        """Write `quadraui-lua/Cargo.toml`, including both path
        dependencies' own `version` requirements (mirrors the real
        manifest: this crate also publishes to crates.io, so neither
        `quadraui` nor `quadraui-binding-core` can be a bare `path` with no
        `version`). Defaults both requirements' minors to `version`'s own
        minor, same as `[package] version`, since they should agree unless
        a test is deliberately exercising drift.
        """
        resolved_quadraui_dep = (
            quadraui_dep_version
            if quadraui_dep_version is not None
            else ".".join(version.split(".")[:2])
        )
        resolved_binding_core_dep = (
            binding_core_dep_version
            if binding_core_dep_version is not None
            else ".".join(version.split(".")[:2])
        )
        (self.root / "quadraui-lua" / "Cargo.toml").write_text(
            "[package]\n"
            'name = "quadraui-lua"\n'
            f'version = "{version}"\n'
            "\n[dependencies]\n"
            f'quadraui = {{ path = "../quadraui", version = "{resolved_quadraui_dep}" }}\n'
            'quadraui-binding-core = { path = "../quadraui-binding-core", '
            f'version = "{resolved_binding_core_dep}" }}\n',
            encoding="utf-8",
        )

    def write_node(self, version: str) -> None:
        (self.root / "quadraui-node" / "package.json").write_text(
            json.dumps({"name": "@quadraui/node", "version": version}),
            encoding="utf-8",
        )

    def __enter__(self) -> "BindingVersionFixtureRepo":
        return self

    def __exit__(self, *exc) -> None:
        self._tmp.cleanup()


def run_check_binding_versions(repo_dir: Path, env: dict[str, str] | None = None):
    return subprocess.run(
        [
            sys.executable,
            str(Path(release_decide.__file__)),
            "check-binding-versions",
            "--repo-dir",
            str(repo_dir),
        ],
        capture_output=True,
        text=True,
        env=env,
    )


class CheckBindingVersionsCommandTests(unittest.TestCase):
    def test_passes_when_minors_match_despite_different_patches(self):
        with BindingVersionFixtureRepo() as repo:
            result = run_check_binding_versions(repo.root)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("0.10", result.stdout)

    def test_fails_when_py_pyproject_minor_disagrees(self):
        with BindingVersionFixtureRepo() as repo:
            repo.write_py_pyproject("0.9.0")
            result = run_check_binding_versions(repo.root)
            self.assertEqual(result.returncode, 1)
            self.assertIn("quadraui-py/pyproject.toml", result.stderr)
            self.assertIn("0.9.0", result.stderr)
            self.assertIn("BINDING_VERSION_POLICY.md", result.stderr)

    def test_fails_when_py_cargo_toml_minor_disagrees(self):
        with BindingVersionFixtureRepo() as repo:
            repo.write_py_cargo("0.11.0")
            result = run_check_binding_versions(repo.root)
            self.assertEqual(result.returncode, 1)
            self.assertIn("quadraui-py/Cargo.toml", result.stderr)

    def test_fails_when_binding_core_minor_disagrees(self):
        with BindingVersionFixtureRepo() as repo:
            repo.write_binding_core("0.1.0")
            result = run_check_binding_versions(repo.root)
            self.assertEqual(result.returncode, 1)
            self.assertIn("quadraui-binding-core/Cargo.toml", result.stderr)

    def test_fails_when_binding_core_quadraui_dependency_requirement_disagrees(self):
        """Safety net for `scripts/release.py prepare`'s own rewrite: even
        when `quadraui-binding-core`'s `[package] version` tracks the
        crate's minor, a stale `quadraui` path dependency `version`
        requirement is caught here rather than only surfacing as a `cargo
        publish`-time resolver error."""
        with BindingVersionFixtureRepo() as repo:
            repo.write_binding_core("0.10.0", dep_version="0.9")
            result = run_check_binding_versions(repo.root)
            self.assertEqual(result.returncode, 1)
            self.assertIn("quadraui-binding-core/Cargo.toml", result.stderr)
            self.assertIn("quadraui` path", result.stderr)
            self.assertIn("0.9", result.stderr)

    def test_fails_when_binding_core_has_no_quadraui_dependency_line(self):
        with BindingVersionFixtureRepo() as repo:
            (repo.root / "quadraui-binding-core" / "Cargo.toml").write_text(
                '[package]\nname = "quadraui-binding-core"\nversion = "0.10.0"\n',
                encoding="utf-8",
            )
            result = run_check_binding_versions(repo.root)
            self.assertEqual(result.returncode, 1)
            self.assertIn("quadraui-binding-core/Cargo.toml", result.stderr)
            self.assertIn("no", result.stderr)

    def test_fails_when_lua_cargo_toml_minor_disagrees(self):
        with BindingVersionFixtureRepo() as repo:
            repo.write_lua("0.1.0")
            result = run_check_binding_versions(repo.root)
            self.assertEqual(result.returncode, 1)
            self.assertIn("quadraui-lua/Cargo.toml", result.stderr)

    def test_fails_when_lua_quadraui_dependency_requirement_disagrees(self):
        with BindingVersionFixtureRepo() as repo:
            repo.write_lua("0.10.4", quadraui_dep_version="0.9")
            result = run_check_binding_versions(repo.root)
            self.assertEqual(result.returncode, 1)
            self.assertIn("quadraui-lua/Cargo.toml", result.stderr)
            self.assertIn("quadraui` path", result.stderr)
            self.assertIn("0.9", result.stderr)

    def test_fails_when_lua_binding_core_dependency_requirement_disagrees(self):
        with BindingVersionFixtureRepo() as repo:
            repo.write_lua("0.10.4", binding_core_dep_version="0.9")
            result = run_check_binding_versions(repo.root)
            self.assertEqual(result.returncode, 1)
            self.assertIn("quadraui-lua/Cargo.toml", result.stderr)
            self.assertIn("quadraui-binding-core` path", result.stderr)
            self.assertIn("0.9", result.stderr)

    def test_fails_when_lua_has_no_quadraui_dependency_line(self):
        with BindingVersionFixtureRepo() as repo:
            (repo.root / "quadraui-lua" / "Cargo.toml").write_text(
                '[package]\nname = "quadraui-lua"\nversion = "0.10.4"\n',
                encoding="utf-8",
            )
            result = run_check_binding_versions(repo.root)
            self.assertEqual(result.returncode, 1)
            self.assertIn("quadraui-lua/Cargo.toml", result.stderr)
            self.assertIn("no", result.stderr)

    def test_fails_when_node_package_json_minor_disagrees(self):
        with BindingVersionFixtureRepo() as repo:
            repo.write_node("0.1.0")
            result = run_check_binding_versions(repo.root)
            self.assertEqual(result.returncode, 1)
            self.assertIn("quadraui-node/package.json", result.stderr)
            self.assertIn("0.1.0", result.stderr)

    def test_fails_naming_every_mismatching_binding_at_once(self):
        with BindingVersionFixtureRepo() as repo:
            repo.write_node("0.1.0")
            repo.write_binding_core("0.1.0")
            result = run_check_binding_versions(repo.root)
            self.assertEqual(result.returncode, 1)
            self.assertIn("quadraui-node/package.json", result.stderr)
            self.assertIn("quadraui-binding-core/Cargo.toml", result.stderr)

    def test_fails_when_crate_manifest_is_missing(self):
        with BindingVersionFixtureRepo() as repo:
            (repo.root / "quadraui" / "Cargo.toml").unlink()
            result = run_check_binding_versions(repo.root)
            self.assertEqual(result.returncode, 1)
            self.assertIn("does not exist", result.stderr)

    def test_fails_when_a_binding_manifest_is_missing(self):
        with BindingVersionFixtureRepo() as repo:
            (repo.root / "quadraui-node" / "package.json").unlink()
            result = run_check_binding_versions(repo.root)
            self.assertEqual(result.returncode, 1)
            self.assertIn("quadraui-node/package.json", result.stderr)
            self.assertIn("does not exist", result.stderr)

    def test_fails_when_package_json_is_not_valid_json(self):
        with BindingVersionFixtureRepo() as repo:
            (repo.root / "quadraui-node" / "package.json").write_text(
                "{not json", encoding="utf-8"
            )
            result = run_check_binding_versions(repo.root)
            self.assertEqual(result.returncode, 1)
            self.assertIn("no readable version", result.stderr)

    def test_needs_neither_cargo_nor_git_on_path(self):
        """Matches `check-lock`'s own floor: no toolchain, no registry cache."""
        with BindingVersionFixtureRepo() as repo:
            repo.write_node("0.1.0")
            env = dict(os.environ)
            env["PATH"] = ""
            result = run_check_binding_versions(repo.root, env=env)
            self.assertEqual(result.returncode, 1)
            self.assertIn("quadraui-node/package.json", result.stderr)


class BindingVersionParsingTests(unittest.TestCase):
    def test_minor_version_drops_the_patch_component(self):
        self.assertEqual(release_decide.minor_version("0.10.3"), "0.10")

    def test_minor_version_keeps_a_prerelease_suffix_on_the_patch(self):
        self.assertEqual(release_decide.minor_version("0.10.3-rc.1"), "0.10")

    def test_package_json_version_reads_the_top_level_field(self):
        self.assertEqual(
            release_decide.package_json_version('{"name": "x", "version": "1.2.3"}'),
            "1.2.3",
        )

    def test_package_json_version_is_none_without_a_version_field(self):
        self.assertIsNone(release_decide.package_json_version('{"name": "x"}'))

    def test_package_json_version_is_none_on_invalid_json(self):
        self.assertIsNone(release_decide.package_json_version("not json"))


class ChangelogSectionTests(unittest.TestCase):
    CHANGELOG = """\
# Changelog

## [Unreleased]

### Added
- nothing yet

## [0.2.0] - 2026-10-08

### Added
- a thing

## [0.1.1] - 2026-09-01

### Fixed
- another thing
"""

    def test_extracts_matching_section_only(self):
        section = release_decide.changelog_section(self.CHANGELOG, "0.2.0")
        self.assertIn("a thing", section)
        self.assertNotIn("another thing", section)
        self.assertNotIn("nothing yet", section)

    def test_missing_section_is_empty(self):
        section = release_decide.changelog_section(self.CHANGELOG, "9.9.9")
        self.assertEqual(section.strip(), "")


class NotesCommandTests(unittest.TestCase):
    def _write_changelog(self, tmp: Path, text: str) -> Path:
        path = tmp / "CHANGELOG.md"
        path.write_text(text)
        return path

    def test_notes_extracts_non_empty_section(self):
        with tempfile.TemporaryDirectory() as tmp_str:
            tmp = Path(tmp_str)
            changelog = self._write_changelog(
                tmp,
                "## [0.2.0] - 2026-10-08\n\n### Added\n- a thing\n\n## [0.1.1]\n",
            )
            out = tmp / "notes.md"
            result = subprocess.run(
                [
                    sys.executable,
                    str(Path(release_decide.__file__)),
                    "notes",
                    "--changelog",
                    str(changelog),
                    "--version",
                    "0.2.0",
                    "--out",
                    str(out),
                ],
                capture_output=True,
                text=True,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("a thing", out.read_text())

    def test_notes_truncates_a_section_over_the_github_release_body_limit(self):
        bullets = "".join(f"- entry {i} " + "x" * 200 + "\n" for i in range(1000))
        with tempfile.TemporaryDirectory() as tmp_str:
            tmp = Path(tmp_str)
            changelog = self._write_changelog(
                tmp,
                f"## [0.2.0] - 2026-10-08\n\n### Added\n{bullets}\n## [0.1.1]\n",
            )
            out = tmp / "notes.md"
            result = subprocess.run(
                [
                    sys.executable,
                    str(Path(release_decide.__file__)),
                    "notes",
                    "--changelog",
                    str(changelog),
                    "--version",
                    "0.2.0",
                    "--out",
                    str(out),
                ],
                capture_output=True,
                text=True,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            notes = out.read_text(encoding="utf-8")
            self.assertGreater(len(bullets), 125_000)
            self.assertLessEqual(len(notes), release_decide.RELEASE_NOTES_MAX_LEN)
            self.assertLessEqual(len(notes), 125_000)
            self.assertTrue(notes.lstrip().startswith("### Added\n- entry 0 "))
            self.assertTrue(
                notes.endswith("see CHANGELOG.md's full `## [0.2.0]` section for the rest)\n")
            )
            # Cut on a line boundary: the last kept bullet is whole.
            kept = notes.rsplit("\n\n…(truncated", 1)[0].splitlines()[-1]
            self.assertTrue(kept.endswith("x" * 200), kept)

    def test_release_notes_leaves_a_section_within_the_limit_unchanged(self):
        section = "### Added\n- a thing\n"
        self.assertEqual(release_decide.release_notes(section, "0.2.0", max_len=100), section)
        self.assertEqual(
            release_decide.release_notes(section, "0.2.0", max_len=len(section)), section
        )

    def test_release_notes_rejects_a_max_len_smaller_than_its_marker(self):
        with self.assertRaises(ValueError):
            release_decide.release_notes("x" * 50, "0.2.0", max_len=10)

    def test_notes_fails_on_missing_section(self):
        with tempfile.TemporaryDirectory() as tmp_str:
            tmp = Path(tmp_str)
            changelog = self._write_changelog(tmp, "## [0.1.1]\n\nsomething\n")
            out = tmp / "notes.md"
            result = subprocess.run(
                [
                    sys.executable,
                    str(Path(release_decide.__file__)),
                    "notes",
                    "--changelog",
                    str(changelog),
                    "--version",
                    "0.2.0",
                    "--out",
                    str(out),
                ],
                capture_output=True,
                text=True,
            )
            self.assertEqual(result.returncode, 1)
            self.assertFalse(out.exists())

    def test_notes_fails_on_empty_section(self):
        with tempfile.TemporaryDirectory() as tmp_str:
            tmp = Path(tmp_str)
            changelog = self._write_changelog(
                tmp, "## [0.2.0]\n\n\n## [0.1.1]\n\nsomething\n"
            )
            out = tmp / "notes.md"
            result = subprocess.run(
                [
                    sys.executable,
                    str(Path(release_decide.__file__)),
                    "notes",
                    "--changelog",
                    str(changelog),
                    "--version",
                    "0.2.0",
                    "--out",
                    str(out),
                ],
                capture_output=True,
                text=True,
            )
            self.assertEqual(result.returncode, 1)
            self.assertFalse(out.exists())


if __name__ == "__main__":
    unittest.main()
