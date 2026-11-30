# quadra-lua authoring eval

Answers one question: **can an agent write a working `quadra-lua` screen for a
real decision, first time, cheaply enough that it beats asking in chat?** The
answer decides whether `quadra-lua` ships at all.

This harness is run **by hand, never in CI**: every real run spends model
budget.

## Layout

```
eval/
  run_eval.py            the runner (stdlib-only Python 3.10+)
  tasks/<name>/
    spec.md              the request, in the words a calling agent would use
    input.json           the fixture handed to the script as app.input
    check.json           scripted interaction(s) + the expected outcome
    reference.lua        a known-good screen: what the mock model replies with,
                         and proof that check.json can be satisfied
```

The headless driver is `quadraui-lua-run/examples/eval_drive.rs`. It loads a
script through `quadraui_lua_run::load`, the same sandbox and `app` contract the
`quadra-lua` binary uses. It then replays a scenario's steps through
`quadraui::tui::testing::TuiDriver` and prints one JSON line describing how the
run ended. The runner builds it (and `quadra-lua`, for `--api-reference`) with
`cargo build` before it starts.

## Tasks

| task | source | widgets a natural answer uses |
|---|---|---|
| `review-triage` | real coord data: the #3155 review leg's findings | form, segmented choices, buttons |
| `epic-work-order` | real coord data: two work orders for epic #3151 | form, read-only rows, selector, text input |
| `morning-decisions` | real coord data: a morning report's "needs a decision" list | form, per-row choices |
| `new-issue-form` | form with validation | text input, dropdown, segmented, validation |
| `file-tree-select` | multi-select tree | tree with toggled rows |
| `pr-master-detail` | master–detail over a table | data_table, then a detail form via `app.screen` |
| `confirm-diff` | confirmation with a diff preview | coloured diff lines, Apply / Cancel |
| `branch-picker` | searchable single choice | palette with live filtering |
| `quarantine-tests` | multi-select over rows | toggles |
| `fix-loop-settings` | settings | number input, dropdown, toggle |

The three coord tasks use real issue numbers, findings and branch names from
this repo's history. Before the live trial, swap `review-triage/input.json` for
the findings of the live review leg you are triaging.

### `check.json`

```json
{
  "width": 120, "height": 30,
  "scenarios": [
    {
      "name": "drop F4, defer F5",
      "steps": [
        {"click_text": {"text": "drop", "row": "F4"}},
        {"click_text": "Submit"}
      ],
      "expect": {"status": "submitted", "value": {"keep": ["F1"], "drop": ["F4"]}, "unordered": true}
    }
  ]
}
```

A task passes only when **every** scenario passes. The steps are:

- `{"click_text": "label"}`: click the first on-screen occurrence of `label`.
- `{"click_text": {"text": "drop", "row": "F4"}}`: click `drop` on the first
  line that also contains `F4`.
- `{"double_click_text": ...}`: the same targets as `click_text`, but a
  double-click.
- `{"key": "Enter"}`: press a named key. The names are `Enter`, `Escape`,
  `Tab`, `BackTab`, `Up`, `Down`, `Left`, `Right`, `Home`, `End`, `PageUp`,
  `PageDown`, `Backspace`, `Delete` and `Space`.
- `{"type": "text"}`: type the text one character at a time.
- `{"ctrl": "s"}`: press Ctrl plus that character.
- `{"expect_screen": "text"}`: the screen must contain `text` at this point.

`expect.status` is one of the following:

- `submitted`: the script called `app.submit`.
- `cancelled`: the script called `app.cancel`, or the user pressed Esc or
  Ctrl-C.
- `no_outcome`: the run is still waiting once the steps are done. For example,
  validation refused a submit.

With `submitted`, `expect.value` is compared after two normalisations. An empty
`{}` equals `[]`, because Lua cannot tell an empty list from an empty map. And
with `"unordered": true` (the default), lists compare as multisets.

The specs describe the screen at the level a calling agent would: the visible
labels the checks click, the output shape, and the default values. They never
name a widget kind. Picking the widgets is the model's job.

## Running

```sh
# Prove each reference screen satisfies its own check (no model, no cost).
python3 quadraui-lua-run/eval/run_eval.py --check-references

# Plumbing check against the scripted mock model (no cost, ~1 min).
python3 quadraui-lua-run/eval/run_eval.py --mock --jobs 6

# The real evaluation: 10 tasks x 3 runs x {sonnet, opus}.
python3 quadraui-lua-run/eval/run_eval.py --models sonnet,opus --runs 3 --jobs 4 \
    --out results.jsonl > results.md
```

The other options are `--tasks a,b` to run a subset and `--claude PATH` to use a
different CLI. `results.md` is the markdown to paste into the issue. The JSON
lines in `--out` hold every attempt's script and the repair feedback, so you can
read what went wrong.

## What a run does

For each task, each model and each run:

1. **First try.** The runner calls
   `claude -p --model <m> --output-format json --tools "" --no-session-persistence`
   with a prompt made of four parts:
   - a short preamble on the `app` contract;
   - the full `quadra-lua --api-reference` output;
   - `spec.md`;
   - a type sketch of `input.json`. The model sees the input's shape, not its
     values.

   The longest fenced code block in the reply is the script.
2. **Check.** The runner drives the script through every scenario in
   `check.json`.
3. **One repair round** on failure. The runner sends the same prompt again,
   plus the failed script and the feedback: the script error with its
   traceback, the step that could not run, or the expected output against the
   actual output, along with the final screen.

Each run records:

- first-try pass;
- pass after repair;
- the failure category of each failed attempt;
- tokens in and out, including cache tokens;
- cost (`total_cost_usd`, summed across both calls);
- wall time.

A run whose model call itself fails (auth, CLI error, timeout) is left out of
the statistics and reported at the top of the table. It says nothing about the
model's script.

### Failure categories

| category | meaning |
|---|---|
| load error | No code block in the reply, a syntax error, or a runtime error that matches none of the patterns below. |
| sandbox violation | The script reached for `io`, `os`, `require`, `load`, `debug` or `coroutine`, or hit the instruction limit. |
| wrong widget API | An unknown kind or field, a schema/type error from `ui.widget` or `handle:set`, an `app.screen` decode failure, or a callback that raised (usually because the event payload was misread). |
| wrong output shape | The script submitted, but the keys or types differ from the expected value. |
| interaction mismatch | A click target is not on screen, the run ended with the wrong status or no decision at all, or the shape is right but the values are wrong. |

If most failures are "wrong widget API", the fix is the reference
(`--api-reference`), not the idea.

## Pass criteria (fixed before running)

`quadra-lua` ships only if **all** of these hold. The runner evaluates the first
two itself.

- **Sonnet:** at least 70% first-try pass and at least 90% after one repair,
  across the 10 tasks × 3 runs.
- **Cost:** the median cost per working screen (runs that passed, including
  their repair call) is under $0.25 on sonnet.
- **Live trial:** the operator settles one real decision with a generated
  screen and prefers it to doing the same in chat. The decision is the
  review-findings triage on a live review leg. Record it as a short comment on
  the issue: the time taken, and what was better or worse.

If sonnet misses but opus passes, record that. Treat it as a fail unless opus
also meets the cost bar.

## Pitfalls the reference screens ran into

The reference screens hit these while they were being written. Expect the
models to hit them too, and check whether the API reference should say so:

- **Event payloads are tuples.** A widget event's payload is
  `{widget_id, inner}`, so a callback reads `p[2]`, then the variant table, for
  example `p[2].ButtonClicked.id`.
- **Empty tables fail validation.** An empty Lua table is sent as `{}`, so an
  array field such as `fields = {}` or `spans = {}` fails validation with
  `is not of type "array"`. Give it at least one element.
- **Text inputs are controlled.** A form `TextInput` must get its `value` set
  back on every `TextInputChanged`. Otherwise each keystroke edits the original
  value, and only the last character survives.
- **The TUI form does not show a field's `validation` message or `hint`.** It
  only shows a `!` marker, so a message the user must read needs its own row,
  for example a `Label`.
- **Typing needs focus first.** A widget only receives typed text after it has
  focus, and `quadra-lua` does not focus the screen's root widget on its own.
  The `branch-picker` check therefore clicks the palette title before typing.
