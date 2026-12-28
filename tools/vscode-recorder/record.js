#!/usr/bin/env node
'use strict';

// Runs `quadraui-edit/tests/corpus/*.toml` through a real `monaco-editor`
// (headless Chromium via Playwright) and reports every fixture whose
// hand-written `expect` doesn't match what that real editor does. See
// `README.md` for the invocation and what each mode does, and
// `tests/corpus/README.md` for the fixture shape this mirrors.

const fs = require('fs');
const http = require('http');
const path = require('path');

const toml = require('@iarna/toml');
const { chromium } = require('playwright');

const { parseKeys, toPlaywrightCombo } = require('./src/keys');
const { parseSetup } = require('./src/setup');
const { rewriteExpect } = require('./src/toml-surgery');
const { versionDiffers, withUpdatedVersion } = require('./src/version-manifest');

const ROOT = __dirname;
const CORPUS_DIR = path.join(ROOT, '..', '..', 'quadraui-edit', 'tests', 'corpus');
const AREAS = ['motion', 'clipboard', 'lines', 'comment', 'multicursor', 'indent'];
const PORT = 8933;

// A browser `userAgent` naming Windows: `tests/corpus/README.md`'s `<C-...>`
// notation is VS Code's Windows/Linux default keymap (`Cmd` isn't spelled
// at all), and monaco's own default keybindings are platform-aware — on a
// Mac host (`navigator.platform`), word motion and others rebind to
// `Alt`/`Cmd`. Recording from any host must see the same keymap regardless
// of where this tool runs.
const WINDOWS_UA =
  'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36';

/**
 * Fixtures whose `expect.regs` is set can never run — mirrors
 * `tests/vscode_corpus.rs::run_fixture`'s own rejection (this engine has
 * no registers). None of the current corpus sets this; kept so a future
 * fixture that does fails loudly here too instead of silently recording
 * whatever monaco happened to do.
 */
function isUnrunnable(fixture) {
  return fixture.expect.regs !== undefined;
}

function startServer() {
  return new Promise((resolve) => {
    const mime = {
      '.html': 'text/html',
      '.js': 'text/javascript',
      '.css': 'text/css',
      '.ttf': 'font/ttf',
    };
    const server = http.createServer((req, res) => {
      const reqPath = decodeURIComponent(req.url.split('?')[0]);
      const filePath = path.join(ROOT, reqPath === '/' ? '/harness.html' : reqPath);
      fs.readFile(filePath, (err, data) => {
        if (err) {
          res.writeHead(404);
          res.end(`not found: ${filePath}`);
          return;
        }
        res.writeHead(200, { 'Content-Type': mime[path.extname(filePath)] || 'application/octet-stream' });
        res.end(data);
      });
    });
    server.listen(PORT, '127.0.0.1', () => resolve(server));
  });
}

/** `{ anchor: {line, col}, head: {line, col} }` from a fixture's selection spec. */
function toSelections(specs) {
  if (!specs || specs.length === 0) return [{ anchor: { line: 0, col: 0 }, head: { line: 0, col: 0 } }];
  return specs;
}

/**
 * Dispatches `fixture`'s `keys` and trailing `paste` field against the
 * page's monaco editor, returning `{ lines, selections, effects }` —
 * `effects` only the clipboard ones this harness can derive (`copy`/
 * `cut`'s captured text, `paste`'s `ClipboardGet`); a `host_command`
 * effect (`Ctrl+G`'s go-to-line) isn't something a headless editor can
 * confirm, so it's never produced here — see `diffEffects`.
 *
 * `Ctrl+C`/`Ctrl+X`/`Ctrl+V` never reach monaco through a synthetic
 * `page.keyboard.press()`: Chromium only runs a focused element's native
 * copy/cut/paste handling for a *physical* keystroke, never one CDP
 * injects (monaco's own browser build deliberately leaves these three
 * unbound in its keybinding service for the same reason — see
 * `clipboard.js`'s "Do not bind cut keybindings in the browser" comment).
 * `window.__copyOrCut`/`window.__paste` call the exact same handlers
 * through `document.execCommand`/`editor.trigger('keyboard', 'paste', …)`
 * instead.
 */
async function runFixture(page, fixture) {
  const { editorOptions, modelOptions, languageId, commentOverrides } = parseSetup(fixture.setup);
  // `window.__setup` (harness.html) itself re-asserts and waits out
  // monaco's own settling before returning — see its doc for why a fixed
  // delay here instead wasn't reliable under this tool's full
  // ~150-fixture run.
  await page.evaluate(
    ([lines, selections, editorOptions, modelOptions, languageId]) =>
      window.__setup(lines, selections, editorOptions, modelOptions, languageId),
    [fixture.lines, toSelections(fixture.selections), editorOptions, modelOptions, languageId]
  );
  // `__setup`'s own settle-loop only confirms monaco's *script-visible*
  // state (model options, `hasTextFocus()`); Chromium's own input
  // pipeline for a just-navigated, just-focused page can still take a
  // moment longer than that under this tool's full ~150-fixture run, and
  // drop a keystroke sent before it's ready. A real wait (not a rAF,
  // which only waits for monaco's side) is the only thing that reliably
  // closed this gap during development.
  await page.waitForTimeout(100);

  const overrideIds = [];
  for (const [lang, entry] of commentOverrides) {
    const id = await page.evaluate(([lang, entry]) => window.__setCommentOverride(lang, entry), [lang, entry]);
    overrideIds.push(id);
  }

  const keys = parseKeys(fixture.keys);
  if (!keys) {
    throw new Error(`unsupported key notation in keys: ${JSON.stringify(fixture.keys)}`);
  }

  const effects = [];
  // `Ctrl+K`'s own chord (the comment-toggle `<C-k><C-c>`/`<C-k><C-u>`
  // second keys, among others) reuses the exact same `(Key::Char, Ctrl)`
  // shape as a standalone `Ctrl+C`/`Ctrl+X`/`Ctrl+V` — only the *token
  // sequence* tells them apart. `chordPending` tracks "the previous
  // dispatched stroke was `Ctrl+K`", so this chord's second key always
  // goes through a real keypress (letting monaco's own keybinding
  // resolution dispatch it) instead of this function's copy/cut/paste
  // special-casing below.
  let chordPending = false;
  for (const stroke of keys) {
    const isChordContinuation = chordPending;
    chordPending = stroke.ctrl && !stroke.shift && !stroke.alt && stroke.name === 'k';

    if (!isChordContinuation && stroke.ctrl && !stroke.shift && !stroke.alt && stroke.name === 'c') {
      const before = await page.evaluate(() => window.__getState());
      const linewise = before.selections.length === 1 && isEmptySelection(before.selections[0]);
      const text = await page.evaluate(() => window.__copyOrCut('copy'));
      await page.waitForTimeout(20);
      if (text !== null) effects.push({ kind: 'clipboard_set', text, linewise });
      continue;
    }
    if (!isChordContinuation && stroke.ctrl && !stroke.shift && !stroke.alt && stroke.name === 'x') {
      const before = await page.evaluate(() => window.__getState());
      const linewise = before.selections.length === 1 && isEmptySelection(before.selections[0]);
      const text = await page.evaluate(() => window.__copyOrCut('cut'));
      await page.waitForTimeout(20);
      if (text !== null) effects.push({ kind: 'clipboard_set', text, linewise });
      continue;
    }
    if (!isChordContinuation && stroke.ctrl && !stroke.shift && !stroke.alt && stroke.name === 'v') {
      // Deferred to `fixture.paste`, same as `EditEngine::handle_key`
      // only ever returning `Effect::ClipboardGet` here and leaving the
      // actual mutation to the host's own later `paste()` call.
      effects.push({ kind: 'clipboard_get' });
      continue;
    }
    await page.keyboard.press(toPlaywrightCombo(stroke));
    await page.waitForTimeout(30);
  }

  if (fixture.paste) {
    await page.evaluate(([text, linewise]) => window.__paste(text, linewise), [fixture.paste.text, fixture.paste.linewise]);
    await page.waitForTimeout(20);
  }

  for (const id of overrideIds) {
    await page.evaluate((id) => window.__clearCommentOverride(id), id);
  }

  const state = await page.evaluate(() => window.__getState());
  return { lines: state.lines, selections: state.selections, effects };
}

function isEmptySelection(sel) {
  return sel.anchor.line === sel.head.line && sel.anchor.col === sel.head.col;
}

function modeName(selections) {
  return isEmptySelection(selections[0]) ? 'insert' : 'select';
}

function selectionsEqual(a, b) {
  if (a.length !== b.length) return false;
  return a.every((s, i) => s.anchor.line === b[i].anchor.line && s.anchor.col === b[i].anchor.col && s.head.line === b[i].head.line && s.head.col === b[i].head.col);
}

/**
 * Compares `fixture.expect.effects` against the recorder's own derived
 * `gotEffects`, skipping (returning `null`, "not verified") the whole
 * comparison the moment either side names a `host_command` — this
 * harness never produces one (see `runFixture`'s doc), so a fixture
 * whose real keymap triggers one can only be confirmed by hand against
 * VS Code's own keybindings.json, not by this tool.
 */
function diffEffects(fixture, gotEffects) {
  const want = fixture.expect.effects;
  if (want === undefined) return null;
  if (want.some((e) => e.kind === 'host_command') || gotEffects.some((e) => e.kind === 'host_command')) {
    return null;
  }
  const same = JSON.stringify(want) === JSON.stringify(gotEffects);
  return same ? null : { want, got: gotEffects };
}

async function main() {
  const args = process.argv.slice(2);
  const write = args.includes('--write');
  const areaFilter = args.includes('--area') ? args[args.indexOf('--area') + 1] : null;
  const labelFilter = args.includes('--label') ? args[args.indexOf('--label') + 1] : null;

  const server = await startServer();
  const browser = await chromium.launch();
  const context = await browser.newContext({ userAgent: WINDOWS_UA });

  let totalCases = 0;
  let totalMatched = 0;
  let totalDiffs = 0;
  let totalUnrunnable = 0;
  let totalEffectsUnverified = 0;
  const diffsByFile = new Map();

  try {
    for (const area of AREAS) {
      if (areaFilter && area !== areaFilter) continue;
      const filePath = path.join(CORPUS_DIR, `${area}.toml`);
      let fileText = fs.readFileSync(filePath, 'utf8');
      const parsed = toml.parse(fileText);
      const cases = parsed.case || [];

      for (const fixture of cases) {
        if (labelFilter && !fixture.label.includes(labelFilter)) continue;
        totalCases += 1;

        if (isUnrunnable(fixture)) {
          totalUnrunnable += 1;
          continue;
        }

        // A fresh page per fixture, rather than one editor reused across
        // all 157 — monaco's own clipboard/composition/language-registry
        // state is process-global enough that a prior fixture's
        // `execCommand('cut')`/language swap left the *next* one's first
        // keystroke silently dropped often enough to be unusable. A fresh
        // page costs a reload, not a correctness bug to chase.
        const page = await context.newPage();
        let got;
        try {
          await page.goto(`http://127.0.0.1:${PORT}/harness.html`);
          await page.waitForFunction(() => window.__ready !== undefined);
          await page.evaluate(() => window.__ready);
          await page.waitForTimeout(40);
          got = await runFixture(page, fixture);
        } catch (err) {
          console.error(`${area}: '${fixture.label}' could not be run: ${err.message}`);
          totalUnrunnable += 1;
          await page.close();
          continue;
        }
        await page.close();

        const gotMode = modeName(got.selections);
        const wantMode = fixture.expect.mode;
        const linesMatch = JSON.stringify(got.lines) === JSON.stringify(fixture.expect.lines);
        const selectionsMatch = selectionsEqual(got.selections, toSelections(fixture.expect.selections));
        const modeMatch = gotMode === wantMode;
        const effectsDiff = diffEffects(fixture, got.effects);
        const effectsHasHostCommand =
          fixture.expect.effects !== undefined && fixture.expect.effects.some((e) => e.kind === 'host_command');
        if (effectsHasHostCommand) totalEffectsUnverified += 1;

        if (linesMatch && selectionsMatch && modeMatch && effectsDiff === null) {
          totalMatched += 1;
          continue;
        }

        totalDiffs += 1;
        const detail = {
          label: fixture.label,
          lines: linesMatch ? null : { want: fixture.expect.lines, got: got.lines },
          selections: selectionsMatch ? null : { want: toSelections(fixture.expect.selections), got: got.selections },
          mode: modeMatch ? null : { want: wantMode, got: gotMode },
          effects: effectsDiff,
        };
        if (!diffsByFile.has(area)) diffsByFile.set(area, []);
        diffsByFile.get(area).push(detail);

        if (write) {
          fileText = rewriteExpect(fileText, fixture.label, {
            lines: linesMatch ? undefined : got.lines,
            mode: modeMatch ? undefined : gotMode,
            selections: selectionsMatch ? undefined : got.selections,
            effects: effectsDiff ? got.effects : undefined,
          });
        }
      }

      if (write && diffsByFile.has(area)) {
        fs.writeFileSync(filePath, fileText);
      }
    }
  } finally {
    await browser.close();
    await new Promise((resolve) => server.close(resolve));
  }

  console.log(`${totalCases} cases: ${totalMatched} matched, ${totalDiffs} diff(s), ${totalUnrunnable} unrunnable, ${totalEffectsUnverified} with an unverified host_command effect`);
  for (const [area, diffs] of diffsByFile) {
    console.log(`\n${area.toUpperCase()} (${diffs.length} diff(s)):`);
    for (const d of diffs) {
      console.log(`  '${d.label}'${write ? ' — rewritten' : ''}`);
      if (d.lines) console.log(`    lines: want ${JSON.stringify(d.lines.want)} got ${JSON.stringify(d.lines.got)}`);
      if (d.selections) console.log(`    selections: want ${JSON.stringify(d.selections.want)} got ${JSON.stringify(d.selections.got)}`);
      if (d.mode) console.log(`    mode: want ${JSON.stringify(d.mode.want)} got ${JSON.stringify(d.mode.got)}`);
      if (d.effects) console.log(`    effects: want ${JSON.stringify(d.effects.want)} got ${JSON.stringify(d.effects.got)}`);
    }
  }

  if (write && !areaFilter && !labelFilter && (totalDiffs > 0 || pinnedVersionDiffers())) {
    updateVersionManifest();
  }

  if (!write && totalDiffs > 0) {
    console.log('\nRe-run with --write to correct these fixtures, then update KNOWN_DEVIATIONS for any that still fail EditEngine.');
    process.exitCode = 1;
  }
}

function pinnedMonacoVersion() {
  const { dependencies } = require('./package.json');
  return dependencies['monaco-editor'];
}

/**
 * Whether `tests/corpus/VSCODE_RECORDER.toml`'s recorded
 * `monaco_editor_version` differs from this tool's own pinned
 * `package.json` version. Used to decide whether a `--write` run that found
 * zero diffs still needs to bump the manifest's version field.
 */
function pinnedVersionDiffers() {
  const manifestPath = path.join(CORPUS_DIR, 'VSCODE_RECORDER.toml');
  const manifest = fs.readFileSync(manifestPath, 'utf8');
  return versionDiffers(manifest, pinnedMonacoVersion());
}

/**
 * Bumps `tests/corpus/VSCODE_RECORDER.toml`'s `date` to today and
 * `monaco_editor_version` to this tool's own pinned `package.json`
 * version, so a run that recorded a real change or a new monaco version
 * leaves behind a record of what it recorded against — see that file's own
 * header comment. Skipped for an `--area`/`--label`-filtered run, which
 * doesn't touch the whole corpus, and for an unfiltered run that found no
 * diffs against an unchanged pinned version, so re-running the recorder on
 * an unchanged version gives no diff.
 */
function updateVersionManifest() {
  const manifestPath = path.join(CORPUS_DIR, 'VSCODE_RECORDER.toml');
  const manifest = fs.readFileSync(manifestPath, 'utf8');
  const today = new Date().toISOString().slice(0, 10);
  fs.writeFileSync(manifestPath, withUpdatedVersion(manifest, pinnedMonacoVersion(), today));
}

main().catch((err) => {
  console.error(err);
  process.exitCode = 1;
});
