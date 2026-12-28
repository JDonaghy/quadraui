# vscode-recorder

Runs `quadraui-edit/tests/corpus/*.toml`'s fixtures through a real
`monaco-editor` (VS Code's own editor core) in a headless Chromium, and
reports — or corrects — every fixture whose `expect` doesn't match what
that real editor does. See `../../quadraui-edit/tests/corpus/README.md`
for the fixture shape and why `expect` must always record VS Code's own
behaviour, never `EditEngine`'s.

## Why a browser at all

`EditEngine` reimplements VS Code's editing commands in Rust; this corpus
is the conformance check that it does so correctly. VS Code's own editor
core (`monaco-editor`) is TypeScript with no Rust-callable form, so the
only way to get a *real* answer — rather than one re-derived by reading
VS Code's source by hand, the way this corpus used to be written — is to
run the actual thing. `monaco-editor` in a headless browser is that: the
same cursor/selection/clipboard code paths a VS Code window runs, with no
window needed.

## Setup

```sh
cd tools/vscode-recorder
npm install
npx playwright install chromium   # once per machine; downloads a pinned Chromium build
```

## Running it

```sh
npm run check                     # reports every mismatch, exits 1 if any (no files changed)
npm run write                     # same, but rewrites each fixture's expect to match monaco
node record.js --check --area clipboard                       # one area only
node record.js --write --label "ctrl+x with a cursor beside"  # one fixture only (substring match)
```

`--write` only ever touches a fixture's `expect.lines`/`expect.selections`/
`expect.mode`/`expect.effects` — never `label`/`lines`/`keys`/`setup`/
`paste`, and never a field the fixture didn't already have (see
`src/toml-surgery.js`) — and only the fields that actually differ, so an
unrelated fixture's file region, including every `# source:`/explanatory
comment, is untouched. A full `--write` run also bumps
`tests/corpus/VSCODE_RECORDER.toml`'s `date` and `monaco_editor_version`.

After a `--write` run, re-run `cargo test -p quadraui-edit --test
vscode_corpus`: a newly-corrected `expect` that `EditEngine` still doesn't
match needs a new `tests/vscode_corpus.rs::KNOWN_DEVIATIONS` entry (with a
comment explaining the real VS Code behaviour and how `EditEngine` diverges
from it); one that now matches and was previously listed there should be
removed from that list.

## On demand and on a schedule, not on every PR

This drives a real headless browser for every one of ~150 fixtures (a few
seconds each, since each fixture gets its own fresh page — see
`record.js`'s own comment on why), and downloads a pinned Chromium build
the first time. That's too slow and too large a dependency to gate every
PR on; `cargo test -p quadraui-edit --test vscode_corpus` (no browser, no
network) is what CI runs per PR, over whatever `expect` this tool last
recorded. Re-run this tool by hand when `EditEngine` grows a new command
this corpus should cover, or periodically (a scheduled CI job) to catch
`monaco-editor`/VS Code behaviour drift between recordings — bump
`package.json`'s `monaco-editor` version first if the point is to record
against a newer one.

## How it works

- `harness.html` hosts one `monaco-editor` instance and exposes
  `window.__setup`/`window.__getState`/`window.__copyOrCut`/`window.__paste`/
  `window.__setCommentOverride` — the only surface `record.js` calls
  directly. Every other key (arrows, `Home`/`End`, `Ctrl+Z`, `Alt+Up`, …)
  goes through a real synthetic `page.keyboard.press()`, so monaco's own
  keybinding resolution and command code runs, not a hand-picked command
  id standing in for it.
- `record.js` runs a browser context with a Windows `userAgent` — this
  corpus's `<C-...>` key notation is VS Code's Windows/Linux default
  keymap, and monaco's own default keybindings are platform-aware, so
  recording from a Mac host without this would silently record macOS's
  rebound keymap instead.
- `src/keys.js` mirrors `quadraui-edit/tests/vscode_corpus.rs::parse_keys`'s
  grammar exactly, turning a fixture's `keys` into Playwright combo
  strings.
- `src/setup.js` mirrors that same test's `host_context_from_setup`,
  turning a fixture's `setup` into monaco's own `IEditorOptions`/
  `ITextModelUpdateOptions`/language-configuration-override calls.
- `src/toml-surgery.js` does the `--write` rewrite without a full TOML
  parse/reserialize round trip (which would lose every comment), by
  locating and replacing just the fields that changed, within just the
  fixture that changed.
