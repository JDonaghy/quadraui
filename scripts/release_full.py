#!/usr/bin/env python3
"""End-to-end quadraui release: prepare → push → PR → merge → promote → wait.

Wraps the existing `release.py prepare` + `release.py promote` steps into a
single guided, resumable workflow.  Pauses for confirmation before each
irreversible action.

Usage:

    python3 scripts/release_full.py 0.2.1
    python3 scripts/release_full.py 0.2.1 --yes   # non-interactive
    python3 scripts/release_full.py 0.2.1 --no-with-py   # crate-only bump

Phases:

  1. Preflight  — repo clean, on develop, version valid, and [Unreleased]
                   or changelog.d/ fragments non-empty
  2. Prepare    — `release.py prepare` (branch, bump, changelog, commit).
                   Passes `--with-py` by default, so `quadraui-py` bumps in
                   lockstep and `release_decide.py check-binding-versions`
                   passes on the promotion PR below; `--no-with-py` opts a
                   crate-only release out.
  3. Bump PR    — push branch, create PR to develop, wait for merge
  4. Promote    — develop → main PR (merge commit), wait for merge
  5. Publish    — wait for CI to publish to crates.io (extended while
                   release.yml for the promotion merge is still running),
                   then push each binding tag (py-v / node-v) separately
                   and dispatch its release workflow if the push didn't
"""
from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
import time
from pathlib import Path

REPO_DIR = Path(__file__).resolve().parent.parent

BOLD = "\033[1m"
GREEN = "\033[32m"
YELLOW = "\033[33m"
RED = "\033[31m"
RESET = "\033[0m"

AUTO_YES = False

# `release_decide.py check-binding-versions` requires `quadraui-py`'s minor
# to track `quadraui`'s on every `develop` -> `main` promotion (unconditional
# -- see `release.py`'s own module docstring), so a bump that goes through
# `release_full.py` must carry `quadraui-py` along in the same `prepare`
# commit by default, the same as a hand-run `release.py prepare --with-py`.
# `--no-with-py` opts a crate-only release out for the rare case
# `quadraui-py` is deliberately staying behind (its own minor already
# matches, or the wheel isn't ready yet) and a human will reconcile the
# binding version separately before promoting.
WITH_PY = True

# `wait_for_checks`'s default poll timeout (seconds). The quadraui CI matrix
# (cargo-semver-checks + win + macos + gallery) routinely runs past the old
# 900s/15min cap on a bump PR's full check set; 2400s/40min gives it enough
# room before `release_full.py` gives up and forces a manual resume.
# Overridable with `--check-timeout`.
CHECK_TIMEOUT = 2400


def banner(phase: str, msg: str) -> None:
    print(f"\n{BOLD}{'=' * 60}{RESET}")
    print(f"{BOLD}  [{phase}] {msg}{RESET}")
    print(f"{BOLD}{'=' * 60}{RESET}\n")


def info(msg: str) -> None:
    print(f"  {GREEN}✓{RESET} {msg}")


def warn(msg: str) -> None:
    print(f"  {YELLOW}⚠{RESET} {msg}")


def fail(msg: str) -> None:
    print(f"\n  {RED}✗ {msg}{RESET}\n", file=sys.stderr)
    sys.exit(1)


def confirm(prompt: str) -> bool:
    if AUTO_YES:
        print(f"\n  {YELLOW}?{RESET} {prompt} [y/N] y (--yes)")
        return True
    try:
        answer = input(f"\n  {YELLOW}?{RESET} {prompt} [y/N] ").strip().lower()
    except EOFError:
        warn("no TTY — use --yes for non-interactive mode")
        return True
    return answer in ("y", "yes")


def run(cmd: list[str], check: bool = True,
        capture: bool = True) -> subprocess.CompletedProcess:
    return subprocess.run(
        cmd, cwd=REPO_DIR, capture_output=capture, text=True, check=check,
    )


def git(args: list[str], check: bool = True) -> subprocess.CompletedProcess:
    return run(["git", *args], check=check)


def gh(args: list[str], check: bool = True) -> subprocess.CompletedProcess:
    return run(["gh", *args], check=check)


def git_branch() -> str:
    return git(["rev-parse", "--abbrev-ref", "HEAD"]).stdout.strip()


def git_clean() -> bool:
    return git(["status", "--porcelain", "--untracked-files=no"]).stdout.strip() == ""


def read_cargo_version() -> str:
    text = (REPO_DIR / "quadraui" / "Cargo.toml").read_text()
    m = re.search(r'(?m)^version\s*=\s*"([^"]+)"', text)
    if not m:
        fail("no version found in quadraui/Cargo.toml")
    return m.group(1)


def check_readme_truth_version_strings(version: str) -> None:
    """Fail before any push if README.md/lib.rs's hard-coded version strings
    don't already match `version`.

    Belt-and-suspenders for `quadraui/tests/readme_truth.rs`
    (`readme_and_lib_doc_state_the_real_version`,
    `readme_leads_with_a_resolvable_published_version`): `release.py
    prepare` keeps these in lockstep with the Cargo.toml bump in the same
    commit, but this catches a hand-run release (or a stale checkout) that
    skipped it, before it ever reaches a push.
    """
    from release import pre_1_0_status_string, published_dependency_version

    want_status = f"`{pre_1_0_status_string(version)}`"
    want_dependency = f'quadraui = {{ version = "{published_dependency_version(version)}"'

    readme = (REPO_DIR / "README.md").read_text()
    lib_rs = (REPO_DIR / "quadraui" / "src" / "lib.rs").read_text()

    problems = []
    if want_status not in readme:
        problems.append(f"README.md's Status section doesn't say {want_status}")
    if want_dependency not in readme:
        problems.append(
            f"README.md's Getting started section doesn't contain {want_dependency!r}"
        )
    if want_status not in lib_rs:
        problems.append(f"quadraui/src/lib.rs's crate doc doesn't say {want_status}")

    if problems:
        fail(
            "README/lib.rs version strings don't match "
            f"{version} (readme_truth.rs will red out on develop):\n    "
            + "\n    ".join(problems)
        )
    info(f"README.md + lib.rs version strings match {version}")


def tag_exists_on_remote(tag: str) -> bool:
    r = git(["ls-remote", "--tags", "origin", f"refs/tags/{tag}"], check=False)
    return tag in r.stdout


def show_remote_file(ref: str, path: str) -> str | None:
    """`path`'s content at `ref` (e.g. `origin/develop`), or None if the
    ref or path doesn't exist."""
    r = git(["show", f"{ref}:{path}"], check=False)
    return r.stdout if r.returncode == 0 else None


def version_already_landed_on_develop(version: str) -> bool:
    """True if `origin/develop` already carries `version`'s bump + a
    matching `CHANGELOG.md` section — i.e. a prior `release_full.py` run's
    bump PR already merged. A re-run must skip `prepare`/`bump_pr` entirely
    in that case rather than re-invoke `release.py prepare` (whose branch
    is long gone post-merge) and open a second, empty bump PR.
    """
    git(["fetch", "origin", "develop"], check=False)
    manifest = show_remote_file("origin/develop", "quadraui/Cargo.toml")
    if manifest is None:
        return False
    m = re.search(r'(?m)^version\s*=\s*"([^"]+)"', manifest)
    if not m or m.group(1) != version:
        return False
    changelog = show_remote_file("origin/develop", "CHANGELOG.md")
    if changelog is None:
        return False
    return bool(re.search(rf"(?m)^## \[{re.escape(version)}\]", changelog))


def check_main_develop_divergence() -> None:
    """Refuse to start the long CI waits below if `origin/main` and
    `origin/develop` have diverged histories: a squash merge of `develop`
    into `main` leaves `main` a same-tree-but-different-history copy, so
    `git merge-tree` reports conflicts (or, when the squashing severed any
    common ancestor entirely, refuses outright with "unrelated histories")
    on the *next* promotion even though there is nothing to actually
    resolve. Detects that specific, recoverable shape (main's tree already
    matches some commit on develop) and prints the exact `-s ours` sync
    recipe regardless of which of those two ways `merge-tree` failed —
    the tree-identity check is what actually proves there's nothing to
    resolve, not the particular exit code. A genuine content divergence
    (main's tree matches no develop commit) is a hard failure a human must
    resolve, and gets a message that distinguishes a real reported
    conflict (exit 1) from `merge-tree` itself failing to run (any other
    non-zero exit — a `git` too old for `--write-tree`, a bad ref, …) so a
    tooling bug doesn't get misread as proven divergent content.
    """
    git(["fetch", "origin", "main", "develop"], check=False)
    if git(["rev-parse", "--verify", "--quiet", "origin/main"], check=False).returncode != 0:
        info("origin/main doesn't exist yet — nothing to diverge from")
        return

    merge_check = git(
        ["merge-tree", "--write-tree", "origin/main", "origin/develop"], check=False
    )
    if merge_check.returncode == 0:
        info("origin/main and origin/develop merge cleanly — no sync needed")
        return

    main_tree = git(["rev-parse", "origin/main^{tree}"]).stdout.strip()
    log = git(["log", "origin/develop", "--format=%H %T"]).stdout.strip()
    match_commit = None
    for line in log.splitlines():
        commit, tree = line.split()
        if tree == main_tree:
            match_commit = commit
            break

    if match_commit is None:
        # `git merge-tree`'s own exit-status contract: 0 is a clean merge,
        # 1 is a real conflict, anything else (128 for "refusing to merge
        # unrelated histories", or an outright `git` usage error) is the
        # command failing to run rather than reporting conflicting content.
        if merge_check.returncode == 1:
            fail(
                "origin/main and origin/develop have genuinely diverged "
                "content — `git merge-tree --write-tree origin/main "
                "origin/develop` reports conflicts, and main's tree matches "
                "no commit on develop. Resolve the divergence by hand "
                "before releasing."
            )
        fail(
            "`git merge-tree --write-tree origin/main origin/develop` could "
            f"not complete (exit {merge_check.returncode}), and main's tree "
            "matches no commit on develop either, so this isn't confirmed "
            "divergence — investigate the command's own failure before "
            f"releasing:\n{merge_check.stderr.strip()}"
        )

    warn(
        "origin/main and origin/develop have diverged histories (merge-tree "
        f"reports conflicts), but main's tree is byte-identical to develop "
        f"commit {match_commit[:12]} — sync before releasing. `develop` is "
        "protected (CLAUDE.md: never commit directly to it), so this lands "
        "through a sync branch + PR, not a direct push:\n"
    )
    print("    git fetch origin main develop")
    print("    git checkout -b sync-main-into-develop origin/develop")
    print(
        "    git merge -s ours origin/main "
        "-m 'Sync main into develop (tree already identical, no content change)'"
    )
    print("    git push -u origin sync-main-into-develop")
    print(
        "    gh pr create --base develop --head sync-main-into-develop "
        "--title 'Sync main into develop' "
        "--body 'main'\\''s tree is already identical to develop; "
        "-s ours records the merge with no content change.'"
    )
    fail(
        "run the sync recipe above, merge that PR, then re-run release_full.py"
    )


def crate_version_published(version: str) -> bool:
    """True when crates.io lists `quadraui` at `version`; False on any
    network or parse error."""
    import urllib.request
    url = "https://crates.io/api/v1/crates/quadraui/versions"
    try:
        req = urllib.request.Request(url, headers={"User-Agent": "quadraui-release/1.0"})
        with urllib.request.urlopen(req, timeout=15) as resp:
            data = json.loads(resp.read())
            versions = [v["num"] for v in data.get("versions", [])]
            return version in versions
    except Exception:
        return False


# `gh run list` statuses for a workflow run that has not finished yet.
ACTIVE_RUN_STATUSES = frozenset(
    {"queued", "in_progress", "waiting", "pending", "requested"}
)

# Hard ceiling (seconds) on how far `wait_for_crate` extends its own timeout
# while `release.yml` is still queued or running, so a stuck run can't hold
# the script forever.
CRATE_WAIT_MAX_EXTENSION = 3 * 3600


def release_workflow_active(sha: str) -> bool:
    """True when `release.yml` has a queued or in-progress run for `sha`."""
    r = gh(["run", "list", "--workflow", "release.yml", "--commit", sha,
            "--json", "status,databaseId"], check=False)
    if r.returncode != 0 or not r.stdout.strip():
        return False
    try:
        runs = json.loads(r.stdout)
    except json.JSONDecodeError:
        return False
    return any(str(run.get("status", "")).lower() in ACTIVE_RUN_STATUSES
               for run in runs)


def remote_main_sha() -> str | None:
    """The SHA `origin/main` points at — after `promote`, the promotion
    merge commit `release.yml` runs on."""
    r = git(["ls-remote", "origin", "refs/heads/main"], check=False)
    if r.returncode != 0 or not r.stdout.strip():
        return None
    return r.stdout.split()[0]


def wait_for_crate(version: str, timeout: int = 600,
                   release_sha: str | None = None) -> bool:
    """Poll crates.io until `quadraui` `version` appears.

    With `release_sha` (the promotion merge commit), the `timeout` deadline
    is not final while `release.yml` for that SHA is still queued or in
    progress: the wait keeps going until the run finishes, up to
    `CRATE_WAIT_MAX_EXTENSION` seconds past the deadline.
    """
    start = time.time()
    deadline = start + timeout
    hard_deadline = deadline + CRATE_WAIT_MAX_EXTENSION
    while True:
        if crate_version_published(version):
            return True
        now = time.time()
        if now >= deadline:
            if (release_sha is None or now >= hard_deadline
                    or not release_workflow_active(release_sha)):
                return False
            print(f"    release.yml for {release_sha[:10]} still running — "
                  "extending the crates.io wait", flush=True)
        print(f"    waiting for quadraui {version} on crates.io...", flush=True)
        time.sleep(15)


# Seconds to wait for a pushed binding tag to start its release workflow
# before falling back to `workflow_dispatch`.
TAG_RUN_GRACE = 120


def binding_release_tags() -> list[tuple[str, str]]:
    """`(tag, workflow file)` for every binding package present in the
    checkout: `py-v<quadraui-py version>` → `quadraui-py-release.yml` and
    `node-v<quadraui-node version>` → `quadraui-node-release.yml`."""
    from release import read_package_json_version, read_version_line
    tags: list[tuple[str, str]] = []
    pyproject = REPO_DIR / "quadraui-py" / "pyproject.toml"
    if pyproject.exists():
        py_version = read_version_line(pyproject.read_text(encoding="utf-8"),
                                       label="quadraui-py/pyproject.toml")
        tags.append((f"py-v{py_version}", "quadraui-py-release.yml"))
    package_json = REPO_DIR / "quadraui-node" / "package.json"
    if package_json.exists():
        node_version = read_package_json_version(
            package_json.read_text(encoding="utf-8"),
            label="quadraui-node/package.json")
        tags.append((f"node-v{node_version}", "quadraui-node-release.yml"))
    return tags


def workflow_has_run_for_ref(workflow: str, ref: str) -> bool:
    """True when `workflow` has any run whose head ref is `ref`."""
    r = gh(["run", "list", "--workflow", workflow, "--branch", ref,
            "--json", "databaseId"], check=False)
    if r.returncode != 0 or not r.stdout.strip():
        return False
    try:
        return bool(json.loads(r.stdout))
    except json.JSONDecodeError:
        return False


def ensure_tag_run(tag: str, workflow: str, grace: int | None = None) -> None:
    """Confirm `workflow` started a run for `tag`; if none appears within
    `grace` seconds, start one with `workflow_dispatch` on the tag."""
    if grace is None:
        grace = TAG_RUN_GRACE
    deadline = time.time() + grace
    while True:
        if workflow_has_run_for_ref(workflow, tag):
            info(f"{workflow} running for {tag}")
            return
        if time.time() >= deadline:
            break
        time.sleep(10)
    warn(f"no {workflow} run for {tag} after {grace}s — dispatching it")
    r = gh(["workflow", "run", workflow, "--ref", tag], check=False)
    if r.returncode != 0:
        fail(f"workflow_dispatch of {workflow} on {tag} failed: "
             f"{r.stderr.strip()}\n  Run manually: "
             f"gh workflow run {workflow} --ref {tag}")
    info(f"dispatched {workflow} on {tag}")


def push_binding_tags() -> None:
    """Tag `origin/main` for each binding package and push each tag on its
    own, then make sure its release workflow actually started. One `git
    push` carrying several tags can leave a tag-triggered workflow
    unfired, so every tag gets a separate push and its own run check."""
    tags = binding_release_tags()
    if not tags:
        return
    git(["fetch", "origin", "main"])
    for tag, workflow in tags:
        if tag_exists_on_remote(tag):
            info(f"{tag} already on remote")
        else:
            if not confirm(f"Tag origin/main as {tag} and push it?"):
                fail("aborted")
            if git(["rev-parse", "--verify", "--quiet", f"refs/tags/{tag}"],
                   check=False).returncode != 0:
                git(["tag", tag, "origin/main"])
            git(["push", "origin", f"refs/tags/{tag}"])
            info(f"pushed {tag}")
        ensure_tag_run(tag, workflow)


def pr_for_branch(base: str, head: str) -> dict | None:
    r = gh(["pr", "list", "--base", base, "--head", head,
            "--json", "url,number,state", "--jq", ".[0]"], check=False)
    if r.returncode == 0 and r.stdout.strip():
        return json.loads(r.stdout.strip())
    return None


def pr_state(number: int) -> str:
    r = gh(["pr", "view", str(number), "--json", "state", "--jq", ".state"],
           check=False)
    return r.stdout.strip()


def pr_checks_status(number: int) -> tuple[str, list[dict]]:
    """Return (overall, checks) where overall is 'pass', 'fail', 'pending', or 'none'."""
    r = gh(["pr", "view", str(number), "--json", "statusCheckRollup",
            "--jq", ".statusCheckRollup"], check=False)
    if r.returncode != 0 or not r.stdout.strip():
        return ("none", [])

    try:
        checks = json.loads(r.stdout.strip())
    except json.JSONDecodeError:
        return ("none", [])

    if not checks:
        return ("none", [])

    # Deduplicate by name — keep the latest run of each check
    by_name: dict[str, dict] = {}
    for c in checks:
        name = c.get("name", "")
        by_name[name] = c
    checks = list(by_name.values())

    failed = [c for c in checks if c.get("conclusion") == "FAILURE"]
    pending = [c for c in checks
               if c.get("status") in ("PENDING", "QUEUED", "IN_PROGRESS", "WAITING")
               or (c.get("status") == "COMPLETED" and not c.get("conclusion"))]
    skipping = [c for c in checks if c.get("conclusion") == "SKIPPED"
                or c.get("status") == "EXPECTED"]
    done = [c for c in checks if c.get("conclusion") in ("SUCCESS", "NEUTRAL", "SKIPPED")]
    if failed:
        return ("fail", checks)
    if pending:
        return ("pending", checks)
    return ("pass", checks)


def wait_for_checks(number: int, label: str, timeout: int | None = None) -> None:
    """Poll until CI checks on a PR reach a terminal state (all done or timed out).

    Non-required failures are warned but don't block — gh pr merge is
    the authority on whether the PR is actually mergeable.
    """
    if timeout is None:
        timeout = CHECK_TIMEOUT
    deadline = time.time() + timeout
    last_msg = ""
    while time.time() < deadline:
        status, checks = pr_checks_status(number)
        if status == "pass":
            info(f"{label} PR #{number}: all checks passed")
            return
        if status == "fail":
            failed = [c["name"] for c in checks if c.get("conclusion") == "FAILURE"]
            warn(f"{label} PR #{number}: non-critical checks failed — {', '.join(failed)}")
            passed = [c for c in checks if c.get("conclusion") in ("SUCCESS", "NEUTRAL", "SKIPPED")]
            info(f"{label} PR #{number}: {len(passed)}/{len(checks)} checks passed, proceeding to merge")
            return
        if status == "none":
            msg = f"    {label} PR #{number}: waiting for checks to start..."
        else:
            pending = [c["name"] for c in checks
                       if c.get("status") in ("PENDING", "QUEUED", "IN_PROGRESS", "WAITING")
                       or (c.get("status") == "COMPLETED" and not c.get("conclusion"))]
            done = len(checks) - len(pending)
            msg = f"    {label} PR #{number}: {done}/{len(checks)} checks done, waiting on: {', '.join(pending[:3])}"
            if len(pending) > 3:
                msg += f" (+{len(pending) - 3} more)"
        if msg != last_msg:
            print(msg, flush=True)
            last_msg = msg
        time.sleep(15)
    fail(f"timed out waiting for {label} PR #{number} checks")


def merge_pr(number: int, label: str, strategy: str) -> None:
    """Wait for checks, then merge with the given strategy."""
    info(f"waiting for CI on {label} PR #{number}...")
    wait_for_checks(number, label)

    info(f"merging {label} PR #{number} (--{strategy})...")
    r = gh(["pr", "merge", str(number), f"--{strategy}"], check=False)
    if r.returncode != 0:
        stderr = r.stderr.strip()
        if "auto-merge" in stderr.lower() or "not allowed" in stderr.lower():
            fail(f"merge failed: {stderr}\n  Merge manually: gh pr merge {number} --{strategy}")
        # Try --auto as fallback (merges when branch protection allows)
        r2 = gh(["pr", "merge", str(number), f"--{strategy}", "--auto"], check=False)
        if r2.returncode != 0:
            fail(f"merge failed: {stderr}\n  Merge manually: gh pr merge {number} --{strategy}")
        info(f"auto-merge enabled on {label} PR #{number} — waiting for merge...")

    deadline = time.time() + 300
    while time.time() < deadline:
        if pr_state(number) == "MERGED":
            info(f"{label} PR #{number} merged")
            return
        time.sleep(10)
    fail(f"timed out waiting for {label} PR #{number} to merge")


# ── Phase 1: Preflight ──────────────────────────────────────────────


def preflight(version: str) -> None:
    banner("1/5", "Preflight checks")

    porcelain = git(["status", "--porcelain", "--untracked-files=no"]).stdout.strip()
    if porcelain:
        fail(f"tracked files are dirty — commit or stash first:\n{porcelain}")

    cur = read_cargo_version()
    from release import parse_version
    if cur == version:
        info(f"version already at {version} (resuming)")
    elif parse_version(version) <= parse_version(cur):
        fail(f"{version} is not greater than current {cur}")
    else:
        info(f"version: {cur} → {version}")

    resuming = cur == version
    text = (REPO_DIR / "CHANGELOG.md").read_text()
    if f"## [{version}]" in text:
        info(f"CHANGELOG already has [{version}] section")
    else:
        from release import ReleaseError, has_unreleased_entries
        try:
            releasable = has_unreleased_entries(text, REPO_DIR)
        except ReleaseError:
            fail("CHANGELOG.md has no [Unreleased] header")
        if not releasable:
            fail(
                "CHANGELOG.md [Unreleased] section is empty and changelog.d/ "
                "has no fragments — nothing to release"
            )
        info("CHANGELOG [Unreleased] or changelog.d/ has unreleased entries")

    if tag_exists_on_remote(f"v{version}"):
        fail(f"v{version} tag already exists on remote — already released?")

    check_main_develop_divergence()

    info("preflight passed")


# ── Phase 2: Prepare ────────────────────────────────────────────────


def _release_branch_cargo_version(branch: str, ref: str) -> str | None:
    """Read `quadraui/Cargo.toml`'s version at `ref` (e.g. `release-0.5.0` or
    `origin/release-0.5.0`), or None if the ref/path doesn't exist."""
    r = git(["show", f"{ref}:quadraui/Cargo.toml"], check=False)
    if r.returncode != 0:
        return None
    m = re.search(r'(?m)^version\s*=\s*"([^"]+)"', r.stdout)
    return m.group(1) if m else None


def find_and_checkout_bumped_release_branch(version: str) -> bool:
    """Detect a `release-<version>` branch — local or remote-only — whose
    tip already carries the version bump, and check it out.

    Lets a re-run resume from *any* starting branch (develop or the release
    branch itself) instead of calling `release.py prepare`, whose
    `checkout -b` aborts if the branch already exists. Returns True if such
    a branch was found and checked out.
    """
    branch = f"release-{version}"

    local = git(["rev-parse", "--verify", "--quiet", f"refs/heads/{branch}"], check=False)
    if local.returncode == 0:
        if _release_branch_cargo_version(branch, branch) == version:
            git(["checkout", branch])
            info(f"found local branch {branch} already bumped to {version} — resuming")
            return True
        return False

    remote = git(["ls-remote", "--heads", "origin", branch], check=False)
    if remote.stdout.strip():
        git(["fetch", "origin", branch])
        if _release_branch_cargo_version(branch, f"origin/{branch}") == version:
            git(["checkout", "-b", branch, f"origin/{branch}"])
            info(f"found remote branch {branch} already bumped to {version} — resuming")
            return True

    return False


def release_py_prepare_cmd(version: str) -> list[str]:
    """The `scripts/release.py prepare` command `prepare` below shells out
    to, including `--with-py` when the global `WITH_PY` flag (default on,
    `--no-with-py` opts out) is set."""
    cmd = [sys.executable, "scripts/release.py", "prepare", version]
    if WITH_PY:
        cmd.append("--with-py")
    return cmd


def prepare(version: str) -> None:
    banner("2/5", f"Prepare release branch for {version}")

    branch = f"release-{version}"
    current = git_branch()

    if current == branch:
        info(f"already on {branch} — skipping prepare")
        check_readme_truth_version_strings(version)
        return

    if read_cargo_version() == version:
        info(f"version already bumped to {version} — skipping prepare")
        check_readme_truth_version_strings(version)
        return

    if find_and_checkout_bumped_release_branch(version):
        check_readme_truth_version_strings(version)
        return

    if current != "develop":
        warn(f"on {current}, switching to develop")
        git(["checkout", "develop"])

    git(["pull", "--ff-only"])

    # Stash untracked files so release.py's strict porcelain check passes
    stashed = False
    porcelain = git(["status", "--porcelain"]).stdout.strip()
    if porcelain:
        untracked_only = all(line.startswith("?? ") for line in porcelain.splitlines())
        if untracked_only:
            git(["stash", "--include-untracked", "-m", "release_full: stash untracked"])
            stashed = True
        else:
            fail("tracked files are dirty — commit or stash first")

    result = subprocess.run(
        release_py_prepare_cmd(version), cwd=REPO_DIR, text=True,
    )

    if stashed:
        git(["stash", "pop"], check=False)

    if result.returncode != 0:
        fail("release.py prepare failed")

    check_readme_truth_version_strings(version)
    info(f"release branch {branch} ready")


# ── Phase 3: Bump PR (release branch → develop) ────────────────────


def bump_pr(version: str) -> None:
    banner("3/5", "Bump PR → develop")

    branch = f"release-{version}"
    check_readme_truth_version_strings(version)

    existing = pr_for_branch("develop", branch)
    if existing and existing["state"] == "MERGED":
        info(f"bump PR #{existing['number']} already merged")
        git(["checkout", "develop"])
        git(["pull", "--ff-only"])
        return

    if existing:
        info(f"bump PR already exists: #{existing['number']}")
        pr_number = existing["number"]
    else:
        if not confirm(f"Push {branch} and create PR to develop?"):
            fail("aborted")

        git(["push", "-u", "origin", branch])
        info(f"pushed {branch}")

        r = gh(["pr", "create",
                "--base", "develop",
                "--head", branch,
                "--title", f"Release v{version} (version bump + CHANGELOG)",
                "--body", f"Bumps quadraui to {version} and retitles CHANGELOG.md."],
               check=False)
        if r.returncode == 0:
            pr_url = r.stdout.strip()
            info(f"bump PR created: {pr_url}")
            pr_number = int(re.search(r"/(\d+)$", pr_url).group(1))
        else:
            warn(f"PR creation failed: {r.stderr}")
            fail("create the PR manually and re-run")
            return

    merge_pr(pr_number, "bump", "squash")

    git(["checkout", "develop"])
    git(["pull", "--ff-only"])


# ── Phase 4: Promote (develop → main) ──────────────────────────────


def promote(version: str) -> None:
    banner("4/5", "Promote develop → main")

    tag = f"v{version}"
    if tag_exists_on_remote(tag):
        info(f"{tag} already on remote — skipping promote")
        return

    existing = pr_for_branch("main", "develop")
    if existing and existing["state"] == "MERGED":
        info(f"promotion PR #{existing['number']} already merged")
        return

    if existing:
        info(f"promotion PR already exists: #{existing['number']}")
        pr_number = existing["number"]
    else:
        changelog_text = (REPO_DIR / "CHANGELOG.md").read_text()
        from release import promotion_pr_body
        body = promotion_pr_body(changelog_text, version)

        if not confirm("Create develop → main promotion PR?"):
            fail("aborted")

        r = gh(["pr", "create",
                "--base", "main",
                "--head", "develop",
                "--title", f"Release v{version}",
                "--body", body],
               check=False)
        if r.returncode == 0:
            pr_url = r.stdout.strip()
            info(f"promotion PR created: {pr_url}")
            pr_number = int(re.search(r"/(\d+)$", pr_url).group(1))
        else:
            warn(f"PR creation failed: {r.stderr}")
            fail("create the PR manually and re-run")
            return

    merge_pr(pr_number, "promotion", "merge")


# ── Phase 5: Wait for publish ───────────────────────────────────────


def publish(version: str) -> None:
    banner("5/5", f"Wait for crates.io publish of {version}")

    if wait_for_crate(version, timeout=10):
        info(f"quadraui {version} already on crates.io")
    else:
        print(f"  Waiting for CI to publish quadraui {version}...")
        print("  (release.yml triggers on main push, then cargo publish)\n")

        if wait_for_crate(version, timeout=900, release_sha=remote_main_sha()):
            info(f"quadraui {version} is live on crates.io")
        else:
            fail(f"timed out waiting for quadraui {version} — check the release workflow")

    push_binding_tags()


# ── Main ────────────────────────────────────────────────────────────


def main() -> None:
    global AUTO_YES, CHECK_TIMEOUT, WITH_PY
    parser = argparse.ArgumentParser(
        description="End-to-end quadraui release.",
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument("version", help="new version to release (e.g. 0.2.1)")
    parser.add_argument("--yes", "-y", action="store_true",
                        help="answer yes to all prompts")
    parser.add_argument("--check-timeout", type=int, default=CHECK_TIMEOUT,
                        help="seconds to wait for a PR's CI checks before "
                             f"giving up (default: {CHECK_TIMEOUT})")
    parser.add_argument("--no-with-py", dest="with_py", action="store_false",
                        default=True,
                        help="don't bump quadraui-py alongside the crate "
                             "(default: bump it, matching `release.py "
                             "prepare --with-py`, so "
                             "`release_decide.py check-binding-versions` "
                             "passes on the promotion PR). Pass this only "
                             "when quadraui-py's minor already matches the "
                             "target and this release is crate-only.")
    args = parser.parse_args()

    if args.yes:
        AUTO_YES = True

    CHECK_TIMEOUT = args.check_timeout
    WITH_PY = args.with_py

    # Add scripts/ to sys.path so we can import release.py helpers
    sys.path.insert(0, str(REPO_DIR / "scripts"))

    preflight(args.version)

    if version_already_landed_on_develop(args.version):
        banner("2-3/5", "Prepare + Bump PR → develop")
        info(
            f"{args.version} is already bumped + changelogged on "
            "origin/develop — a prior run's bump PR already merged. "
            "Skipping prepare and bump PR entirely instead of re-running "
            "release.py prepare (whose branch is long gone) and opening a "
            "second, empty bump PR."
        )
        git(["checkout", "develop"])
        git(["pull", "--ff-only"])
    else:
        prepare(args.version)
        bump_pr(args.version)

    promote(args.version)
    publish(args.version)

    print(f"\n  {GREEN}{BOLD}quadraui {args.version} released successfully.{RESET}\n")


if __name__ == "__main__":
    main()
