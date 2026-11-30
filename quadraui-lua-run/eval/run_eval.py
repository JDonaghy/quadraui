#!/usr/bin/env python3
"""Can an agent author a working quadra-lua decision screen first time?

Runs every task under ``eval/tasks/`` against every requested model:
asks the model (through ``claude -p``) for a script, drives that script
headlessly through ``quadraui_lua_run::load`` + ``TuiDriver`` (the
``eval_drive`` example) with each scenario in the task's ``check.json``,
allows one repair round on failure, and prints a markdown results table.

Run by hand only -- every real run spends model budget. ``--mock`` swaps
the model for a scripted stand-in (it replays each task's
``reference.lua``, with a deliberate fault injected into some first
attempts so the repair path and every failure category are exercised)
and costs nothing. See ``eval/README.md``.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import json
import os
import re
import statistics
import subprocess
import sys
import tempfile
import time
from dataclasses import asdict, dataclass, field
from pathlib import Path

EVAL_DIR = Path(__file__).resolve().parent
TASKS_DIR = EVAL_DIR / "tasks"
CRATE_DIR = EVAL_DIR.parent
REPO_ROOT = CRATE_DIR.parent

CATEGORIES = [
    "load error",
    "sandbox violation",
    "wrong widget API",
    "wrong output shape",
    "interaction mismatch",
]

# Pass criteria from the issue, fixed before any run.
SONNET_FIRST_TRY_BAR = 0.70
SONNET_AFTER_REPAIR_BAR = 0.90
MEDIAN_COST_BAR_USD = 0.25

MODEL_TIMEOUT_S = 600
DRIVE_TIMEOUT_S = 60


# ── tasks ────────────────────────────────────────────────────────────


@dataclass
class Task:
    name: str
    spec: str
    input: object
    check: dict
    reference: str | None

    @staticmethod
    def load(path: Path) -> "Task":
        reference = path / "reference.lua"
        return Task(
            name=path.name,
            spec=(path / "spec.md").read_text().strip(),
            input=json.loads((path / "input.json").read_text()),
            check=json.loads((path / "check.json").read_text()),
            reference=reference.read_text() if reference.exists() else None,
        )


def load_tasks(names: list[str] | None) -> list[Task]:
    dirs = [p for p in sorted(TASKS_DIR.iterdir()) if p.is_dir()]
    if names:
        wanted = set(names)
        unknown = wanted - {p.name for p in dirs}
        if unknown:
            sys.exit(f"unknown task(s): {', '.join(sorted(unknown))}")
        dirs = [p for p in dirs if p.name in wanted]
    return [Task.load(p) for p in dirs]


def describe_shape(value: object, indent: str = "") -> str:
    """A compact, human-readable type sketch of ``value`` -- the "input
    schema" the model is given alongside the spec."""
    if isinstance(value, dict):
        if not value:
            return "{}"
        inner = indent + "  "
        lines = [f"{inner}{key}: {describe_shape(v, inner)}" for key, v in value.items()]
        return "{\n" + "\n".join(lines) + f"\n{indent}}}"
    if isinstance(value, list):
        if not value:
            return "array (empty)"
        return f"array of {describe_shape(value[0], indent)}"
    if isinstance(value, bool):
        return "boolean"
    if isinstance(value, (int, float)):
        return "number"
    if isinstance(value, str):
        return "string"
    return "null"


# ── building and driving ─────────────────────────────────────────────


@dataclass
class Tools:
    quadra_lua: Path
    eval_drive: Path


def build_tools() -> Tools:
    subprocess.run(
        [
            "cargo",
            "build",
            "-q",
            "-p",
            "quadraui-lua-run",
            "--bin",
            "quadra-lua",
            "--example",
            "eval_drive",
        ],
        cwd=REPO_ROOT,
        check=True,
    )
    meta = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--no-deps"],
        cwd=REPO_ROOT,
        check=True,
        capture_output=True,
        text=True,
    )
    target = Path(json.loads(meta.stdout)["target_directory"]) / "debug"
    exe = ".exe" if os.name == "nt" else ""
    return Tools(
        quadra_lua=target / f"quadra-lua{exe}",
        eval_drive=target / "examples" / f"eval_drive{exe}",
    )


def api_reference(tools: Tools) -> str:
    return subprocess.run(
        [str(tools.quadra_lua), "--api-reference"],
        check=True,
        capture_output=True,
        text=True,
    ).stdout


def drive(tools: Tools, script: str, task: Task, scenario: dict) -> dict:
    """Runs one scenario of ``task`` against ``script``; returns
    ``eval_drive``'s JSON report (or a synthetic error report if the
    driver itself failed or timed out)."""
    with tempfile.TemporaryDirectory(prefix="quadra-lua-eval-") as tmp:
        script_path = Path(tmp) / "screen.lua"
        drive_path = Path(tmp) / "drive.json"
        script_path.write_text(script)
        drive_path.write_text(
            json.dumps(
                {
                    "input": scenario.get("input", task.input),
                    "width": task.check.get("width", 100),
                    "height": task.check.get("height", 30),
                    "steps": scenario.get("steps", []),
                }
            )
        )
        try:
            proc = subprocess.run(
                [str(tools.eval_drive), str(script_path), str(drive_path)],
                capture_output=True,
                text=True,
                timeout=DRIVE_TIMEOUT_S,
            )
        except subprocess.TimeoutExpired:
            return {"phase": "interact", "status": "error", "error": "driver timed out"}
        if proc.returncode != 0 or not proc.stdout.strip():
            return {
                "phase": "load",
                "status": "error",
                "error": f"driver exited {proc.returncode}: {proc.stderr.strip()}",
            }
        return json.loads(proc.stdout.strip().splitlines()[-1])


# ── judging ──────────────────────────────────────────────────────────


def normalize(value: object, unordered: bool) -> object:
    """An empty Lua table serializes as ``{}`` whether it was meant as a
    list or a map, so ``{}`` and ``[]`` compare equal; with
    ``unordered``, every list compares as a multiset."""
    if isinstance(value, dict):
        if not value:
            return []
        return {k: normalize(v, unordered) for k, v in value.items()}
    if isinstance(value, list):
        items = [normalize(v, unordered) for v in value]
        if unordered:
            items.sort(key=lambda v: json.dumps(v, sort_keys=True))
        return items
    if isinstance(value, float) and value.is_integer():
        return int(value)
    return value


def shape_of(value: object) -> object:
    """Keys and types only, values erased -- tells a wrong-shape
    submission apart from a right-shape submission with the wrong
    choices in it."""
    if isinstance(value, dict):
        return {k: shape_of(v) for k, v in sorted(value.items())}
    if isinstance(value, list):
        kinds = sorted({json.dumps(shape_of(v), sort_keys=True) for v in value})
        return ["list", kinds[0] if len(kinds) == 1 else kinds]
    if isinstance(value, bool):
        return "bool"
    if isinstance(value, (int, float)):
        return "number"
    if isinstance(value, str):
        return "string"
    return "null"


def shapes_match(got: object, want: object) -> bool:
    """Shape equality that lets an empty list match a list of anything."""
    if isinstance(want, dict):
        return isinstance(got, dict) and set(got) == set(want) and all(
            shapes_match(got[k], want[k]) for k in want
        )
    if isinstance(want, list):
        if not isinstance(got, list):
            return False
        if not got or not want:
            return True
        return all(shapes_match(g, want[0]) for g in got)
    if isinstance(want, (int, float)) and not isinstance(want, bool):
        return isinstance(got, (int, float)) and not isinstance(got, bool)
    return type(got) is type(want)


SANDBOX_PATTERNS = [
    r"instruction limit exceeded",
    r"--allow-read",
    r"--allow-require",
    r"\bfs\.read\b",
    r"\brequire\b",
    r"global '(io|os|require|load|loadstring|dofile|loadfile|debug|coroutine|package|collectgarbage|string\.dump)'",
    r"field '(dump|execute|getenv|open|popen|remove|rename|exit)'",
]
WIDGET_API_PATTERNS = [
    r"unknown widget kind",
    r"unknown field for widget kind",
    r"is not of type",
    r"is a required property",
    r"is not valid under any of the given schemas",
    r"is not one of",
    r"app\.screen\(",
    r"callback for \"",
    r"expected a table of fields",
    r"handle:",
]


def classify_error(message: str) -> str:
    for pattern in SANDBOX_PATTERNS:
        if re.search(pattern, message):
            return "sandbox violation"
    for pattern in WIDGET_API_PATTERNS:
        if re.search(pattern, message):
            return "wrong widget API"
    return "load error"


@dataclass
class Verdict:
    passed: bool
    category: str | None = None
    feedback: str = ""


def judge(task: Task, reports: list[tuple[dict, dict]]) -> Verdict:
    """Passes only if every scenario passed; otherwise the first failing
    scenario names the category and carries the repair feedback."""
    for scenario, report in reports:
        expect = scenario["expect"]
        name = scenario.get("name", "scenario")
        status = report.get("status")
        error = report.get("error") or ""
        screen = (report.get("screen") or "").rstrip()
        screen_note = f"\nFinal screen:\n{screen}" if screen else ""
        if status == "error":
            where = "while loading" if report.get("phase") == "load" else "during the interaction"
            return Verdict(
                False,
                classify_error(error),
                f"Scenario '{name}': the script raised {where}:\n{error}{screen_note}",
            )
        if status == "step_failed":
            step = scenario["steps"][report.get("failed_step") or 0]
            return Verdict(
                False,
                "interaction mismatch",
                f"Scenario '{name}': step {json.dumps(step)} could not run: {error}{screen_note}",
            )
        if status != expect["status"]:
            got = status if status != "no_outcome" else "no decision (neither submit nor cancel)"
            return Verdict(
                False,
                "interaction mismatch",
                f"Scenario '{name}': after steps {json.dumps(scenario.get('steps', []))} "
                f"expected {expect['status']}, got {got}.{screen_note}",
            )
        if status == "submitted" and "value" in expect:
            unordered = expect.get("unordered", True)
            got = normalize(report.get("value"), unordered)
            want = normalize(expect["value"], unordered)
            if got != want:
                category = (
                    "interaction mismatch"
                    if shapes_match(got, want)
                    else "wrong output shape"
                )
                return Verdict(
                    False,
                    category,
                    f"Scenario '{name}': after steps {json.dumps(scenario.get('steps', []))} "
                    f"the script submitted {json.dumps(report.get('value'))} "
                    f"but the expected output is {json.dumps(expect['value'])}.",
                )
    return Verdict(True)


def check_script(tools: Tools, task: Task, script: str | None) -> Verdict:
    if not script:
        return Verdict(False, "load error", "The reply contained no ```lua code block.")
    reports = [(s, drive(tools, script, task, s)) for s in task.check["scenarios"]]
    return judge(task, reports)


# ── the model ────────────────────────────────────────────────────────

PROMPT_HEADER = """\
You are writing a script for quadra-lua, a sandboxed Lua 5.4 runtime that
shows a disposable terminal UI and prints the user's decision to stdout as
JSON. The script gets the input as `app.input`, builds widgets with
`ui.widget`, shows exactly one of them full-screen with `app.screen(id)`
(call it again later to switch screens), reacts to events with
`handle:on`, and ends the run with `app.submit(value)` or `app.cancel()`.
The sandbox has no io, os, require, load, debug or coroutine. Esc and
Ctrl-C already cancel; you do not need to handle them.

Reply with the complete script in a single ```lua code block and nothing
that needs running first.
"""


def first_prompt(task: Task, reference: str) -> str:
    return (
        f"{PROMPT_HEADER}\n"
        f"Task: {task.name}\n\n"
        f"## quadra-lua --api-reference\n\n{reference}\n"
        f"## What the calling agent wants\n\n{task.spec}\n\n"
        f"## Shape of app.input\n\n{describe_shape(task.input)}\n"
    )


def repair_prompt(task: Task, reference: str, script: str, feedback: str) -> str:
    return (
        f"{first_prompt(task, reference)}\n"
        "## Repair round\n\n"
        "Your previous script was run through a scripted check and failed.\n\n"
        f"```lua\n{script}\n```\n\n"
        f"{feedback}\n\n"
        "Reply with the corrected complete script in a single ```lua code block.\n"
    )


@dataclass
class ModelReply:
    script: str | None
    cost_usd: float
    input_tokens: int
    output_tokens: int
    seconds: float
    error: str | None = None


def extract_lua(text: str) -> str | None:
    blocks = re.findall(r"```(?:lua)?[ \t]*\n(.*?)```", text, re.DOTALL)
    return max(blocks, key=len) if blocks else None


def ask_model(model_cmd: list[str], model: str, prompt: str) -> ModelReply:
    start = time.monotonic()
    try:
        proc = subprocess.run(
            [
                *model_cmd,
                "-p",
                "--model",
                model,
                "--output-format",
                "json",
                "--tools",
                "",
                "--no-session-persistence",
            ],
            input=prompt,
            capture_output=True,
            text=True,
            timeout=MODEL_TIMEOUT_S,
        )
    except subprocess.TimeoutExpired:
        return ModelReply(None, 0.0, 0, 0, time.monotonic() - start, "model call timed out")
    seconds = time.monotonic() - start
    try:
        reply = json.loads(proc.stdout)
    except json.JSONDecodeError:
        return ModelReply(
            None, 0.0, 0, 0, seconds, f"model exited {proc.returncode}: {proc.stderr.strip()[:500]}"
        )
    usage = reply.get("usage") or {}
    input_tokens = sum(
        int(usage.get(key) or 0)
        for key in ("input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens")
    )
    return ModelReply(
        script=extract_lua(reply.get("result") or ""),
        cost_usd=float(reply.get("total_cost_usd") or 0.0),
        input_tokens=input_tokens,
        output_tokens=int(usage.get("output_tokens") or 0),
        seconds=seconds,
        error=(reply.get("result") or "model call failed") if reply.get("is_error") else None,
    )


class ModelCallError(Exception):
    """The model call itself failed (auth, CLI, timeout) -- not a fact
    about the model's script, so the run is left out of the results."""


# ── the scripted mock model ──────────────────────────────────────────

# Faults the mock injects into some first attempts, one per category, so
# a mock run walks every classification and the repair path.
MOCK_FAULTS = {
    "load error": "local broken = = 1\n",
    "sandbox violation": 'local hosts = io.open("/etc/hosts")\n',
    "wrong widget API": 'ui.widget("switch", { id = "mock-probe", valeu = true })\n',
    "wrong output shape": (
        "local real_submit = app.submit\n"
        "app.submit = function(v) real_submit({ result = v }) end\n"
    ),
    "interaction mismatch": "app.submit = function(_) end\n",
}


def mock_fault_for(task_name: str, run: int) -> str | None:
    """Deterministic: roughly every other (task, run) pair gets a fault
    on its first attempt, rotating through the categories."""
    names = sorted(p.name for p in TASKS_DIR.iterdir() if p.is_dir())
    idx = names.index(task_name) if task_name in names else 0
    slot = idx + run
    if slot % 2:
        return None
    return list(MOCK_FAULTS)[(slot // 2) % len(MOCK_FAULTS)]


def mock_model_main() -> int:
    """Stands in for ``claude -p --output-format json``: reads the prompt
    on stdin, replies with the task's reference script (with a fault
    prepended on a faulted first attempt), and reports zero cost."""
    prompt = sys.stdin.read()
    match = re.search(r"^Task: (\S+)$", prompt, re.MULTILINE)
    run_match = re.search(r"^Mock-run: (\d+)$", prompt, re.MULTILINE)
    if not match:
        print(json.dumps({"is_error": True, "result": "mock: no Task: line"}))
        return 0
    task = Task.load(TASKS_DIR / match.group(1))
    script = task.reference or ""
    is_repair = "## Repair round" in prompt
    fault = None if is_repair else mock_fault_for(task.name, int(run_match.group(1)) if run_match else 0)
    if fault:
        script = MOCK_FAULTS[fault] + script
    words = len(prompt.split())
    print(
        json.dumps(
            {
                "type": "result",
                "is_error": False,
                "result": f"```lua\n{script}```\n",
                "total_cost_usd": 0.0,
                "usage": {"input_tokens": words, "output_tokens": len(script.split())},
            }
        )
    )
    return 0


# ── one run ──────────────────────────────────────────────────────────


@dataclass
class RunRecord:
    task: str
    model: str
    run: int
    first_try_pass: bool = False
    pass_after_repair: bool = False
    first_category: str | None = None
    final_category: str | None = None
    cost_usd: float = 0.0
    input_tokens: int = 0
    output_tokens: int = 0
    model_seconds: float = 0.0
    wall_seconds: float = 0.0
    feedback: list[str] = field(default_factory=list)
    infra_error: str | None = None
    scripts: list[str] = field(default_factory=list)


def run_one(
    tools: Tools, reference: str, model_cmd: list[str], mock: bool, task: Task, model: str, run: int
) -> RunRecord:
    start = time.monotonic()
    record = RunRecord(task=task.name, model=model, run=run)

    def ask(prompt: str) -> str | None:
        if mock:
            prompt = f"Mock-run: {run}\n{prompt}"
        reply = ask_model(model_cmd, model, prompt)
        record.cost_usd += reply.cost_usd
        record.input_tokens += reply.input_tokens
        record.output_tokens += reply.output_tokens
        record.model_seconds += reply.seconds
        if reply.error:
            raise ModelCallError(reply.error)
        record.scripts.append(reply.script or "")
        return reply.script

    try:
        attempt(record, tools, task, reference, ask)
    except ModelCallError as err:
        record.infra_error = str(err)
    record.wall_seconds = time.monotonic() - start
    return record


def attempt(record: RunRecord, tools: Tools, task: Task, reference: str, ask) -> None:
    """First try, then (on failure) the one repair round."""
    script = ask(first_prompt(task, reference))
    verdict = check_script(tools, task, script)
    record.first_try_pass = verdict.passed
    record.pass_after_repair = verdict.passed
    if not verdict.passed:
        record.first_category = verdict.category
        record.feedback.append(verdict.feedback)
        script = ask(repair_prompt(task, reference, script or "", verdict.feedback))
        verdict = check_script(tools, task, script)
        record.pass_after_repair = verdict.passed
        if not verdict.passed:
            record.final_category = verdict.category
            record.feedback.append(verdict.feedback)


# ── the report ───────────────────────────────────────────────────────


def pct(n: int, d: int) -> str:
    return f"{n}/{d} ({100 * n / d:.0f}%)" if d else "–"


def money(x: float | None) -> str:
    return "–" if x is None else f"${x:.3f}"


def median_or_none(values: list[float]) -> float | None:
    return statistics.median(values) if values else None


def render_report(all_records: list[RunRecord], mock: bool) -> str:
    out: list[str] = []
    records = [r for r in all_records if not r.infra_error]
    infra = [r for r in all_records if r.infra_error]
    if infra:
        out.append(
            f"> **{len(infra)} run(s) excluded**: the model call itself failed "
            f"(first error: {infra[0].infra_error.strip()[:200]!r}). Fix that and re-run.\n"
        )
    models = sorted({r.model for r in records}, key=lambda m: (m != "sonnet", m))
    tasks = sorted({r.task for r in records})
    if mock:
        out.append("> **Mock run** -- scripted model, zero cost; proves the plumbing only.\n")

    out.append("### Summary\n")
    out.append(
        "| model | runs | first-try pass | pass after repair | median cost / working screen | median wall time |"
    )
    out.append("|---|---|---|---|---|---|")
    summary: dict[str, dict] = {}
    for model in models:
        rs = [r for r in records if r.model == model]
        first = sum(r.first_try_pass for r in rs)
        after = sum(r.pass_after_repair for r in rs)
        working_costs = [r.cost_usd for r in rs if r.pass_after_repair]
        med_cost = median_or_none(working_costs)
        med_wall = median_or_none([r.wall_seconds for r in rs])
        summary[model] = {"n": len(rs), "first": first, "after": after, "cost": med_cost}
        out.append(
            f"| {model} | {len(rs)} | {pct(first, len(rs))} | {pct(after, len(rs))} | "
            f"{money(med_cost)} | {med_wall:.1f}s |"
        )

    out.append("\n### Per task\n")
    out.append(
        "| task | model | first-try | after repair | first-try failures | still failing after repair | mean cost | mean tokens in/out | mean wall |"
    )
    out.append("|---|---|---|---|---|---|---|---|---|")
    for task in tasks:
        for model in models:
            rs = [r for r in records if r.task == task and r.model == model]
            if not rs:
                continue
            firsts = ", ".join(sorted(r.first_category for r in rs if r.first_category)) or "–"
            finals = ", ".join(sorted(r.final_category for r in rs if r.final_category)) or "–"
            n = len(rs)
            out.append(
                f"| {task} | {model} | {sum(r.first_try_pass for r in rs)}/{n} | "
                f"{sum(r.pass_after_repair for r in rs)}/{n} | {firsts} | {finals} | "
                f"{money(sum(r.cost_usd for r in rs) / n)} | "
                f"{sum(r.input_tokens for r in rs) // n}/{sum(r.output_tokens for r in rs) // n} | "
                f"{sum(r.wall_seconds for r in rs) / n:.1f}s |"
            )

    out.append("\n### Failure categories (first attempt / after repair)\n")
    out.append("| category | " + " | ".join(models) + " |")
    out.append("|---|" + "---|" * len(models))
    for category in CATEGORIES:
        cells = []
        for model in models:
            rs = [r for r in records if r.model == model]
            first = sum(r.first_category == category for r in rs)
            final = sum(r.final_category == category for r in rs)
            cells.append(f"{first} / {final}")
        out.append(f"| {category} | " + " | ".join(cells) + " |")

    out.append("\n### Pass criteria\n")
    sonnet = summary.get("sonnet")
    if sonnet and sonnet["n"]:
        first_rate = sonnet["first"] / sonnet["n"]
        after_rate = sonnet["after"] / sonnet["n"]
        cost = sonnet["cost"]
        out.append(
            f"- Sonnet first-try ≥ {SONNET_FIRST_TRY_BAR:.0%}: "
            f"{'PASS' if first_rate >= SONNET_FIRST_TRY_BAR else 'FAIL'} ({first_rate:.0%})"
        )
        out.append(
            f"- Sonnet after one repair ≥ {SONNET_AFTER_REPAIR_BAR:.0%}: "
            f"{'PASS' if after_rate >= SONNET_AFTER_REPAIR_BAR else 'FAIL'} ({after_rate:.0%})"
        )
        cost_ok = cost is not None and cost < MEDIAN_COST_BAR_USD
        out.append(
            f"- Sonnet median cost per working screen < ${MEDIAN_COST_BAR_USD:.2f}: "
            f"{'PASS' if cost_ok else 'FAIL'} ({money(cost)})"
        )
    else:
        out.append("- Sonnet was not part of this run; the sonnet criteria are not evaluated.")
    for model, s in summary.items():
        if model == "sonnet" or not s["n"]:
            continue
        cost_ok = s["cost"] is not None and s["cost"] < MEDIAN_COST_BAR_USD
        out.append(
            f"- {model} (fallback, counts only if it also meets the cost bar): "
            f"first-try {s['first'] / s['n']:.0%}, after repair {s['after'] / s['n']:.0%}, "
            f"median cost {money(s['cost'])} ({'meets' if cost_ok else 'misses'} the cost bar)"
        )
    out.append("- Live trial (operator, review-findings triage on a live review leg): record separately.")
    return "\n".join(out) + "\n"


# ── main ─────────────────────────────────────────────────────────────


def main() -> int:
    if "--mock-model-reply" in sys.argv:
        return mock_model_main()

    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--models", default="sonnet,opus", help="comma-separated model aliases")
    parser.add_argument("--runs", type=int, default=3, help="runs per task per model")
    parser.add_argument("--tasks", help="comma-separated task names (default: all)")
    parser.add_argument("--jobs", type=int, default=1, help="runs in parallel")
    parser.add_argument("--claude", default="claude", help="the claude CLI to invoke")
    parser.add_argument(
        "--mock",
        action="store_true",
        help="use the scripted mock model instead of claude (no cost; plumbing check)",
    )
    parser.add_argument(
        "--check-references",
        action="store_true",
        help="only run each task's reference.lua through its check.json, no model",
    )
    parser.add_argument("--out", type=Path, help="write per-run records here as JSON lines")
    args = parser.parse_args()

    tasks = load_tasks(args.tasks.split(",") if args.tasks else None)
    tools = build_tools()

    if args.check_references:
        failed = 0
        for task in tasks:
            verdict = check_script(tools, task, task.reference)
            status = "ok" if verdict.passed else f"FAIL ({verdict.category})"
            print(f"{task.name}: {status}")
            if not verdict.passed:
                print("  " + verdict.feedback.replace("\n", "\n  "))
                failed += 1
        return 1 if failed else 0

    reference = api_reference(tools)
    model_cmd = (
        [sys.executable, str(Path(__file__).resolve()), "--mock-model-reply"]
        if args.mock
        else [args.claude]
    )
    models = [m.strip() for m in args.models.split(",") if m.strip()]
    jobs = [(task, model, run) for model in models for task in tasks for run in range(args.runs)]

    records: list[RunRecord] = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=max(1, args.jobs)) as pool:
        futures = {
            pool.submit(run_one, tools, reference, model_cmd, args.mock, *job): job for job in jobs
        }
        for future in concurrent.futures.as_completed(futures):
            record = future.result()
            records.append(record)
            if record.infra_error:
                mark = f"model call failed: {record.infra_error.strip()[:120]}"
            elif record.first_try_pass:
                mark = "pass"
            else:
                mark = "pass after repair" if record.pass_after_repair else "fail"
            print(
                f"[{len(records)}/{len(jobs)}] {record.model} {record.task} #{record.run}: {mark}"
                + (f" ({record.first_category})" if record.first_category else ""),
                file=sys.stderr,
            )

    records.sort(key=lambda r: (r.model, r.task, r.run))
    out_path = args.out or Path(tempfile.gettempdir()) / f"quadra-lua-eval-{int(time.time())}.jsonl"
    with out_path.open("w") as f:
        for record in records:
            f.write(json.dumps(asdict(record)) + "\n")
    print(f"per-run records: {out_path}", file=sys.stderr)

    print(render_report(records, args.mock))
    return 0


if __name__ == "__main__":
    sys.exit(main())
