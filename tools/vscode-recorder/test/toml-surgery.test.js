'use strict';

const assert = require('node:assert/strict');
const test = require('node:test');

const {
  quoteString,
  serializeLines,
  serializeSelections,
  serializeEffects,
  rewriteExpect,
} = require('../src/toml-surgery');

test('quoteString escapes backslash, quote and control characters', () => {
  assert.equal(quoteString('a"b\\c\nd'), '"a\\"b\\\\c\\nd"');
});

test('serializeLines is always single-line', () => {
  assert.equal(serializeLines(['a', 'b']), '["a", "b"]');
});

test('serializeSelections is single-line for one selection', () => {
  assert.equal(
    serializeSelections([{ anchor: { line: 0, col: 0 }, head: { line: 0, col: 1 } }]),
    '[{ anchor = { line = 0, col = 0 }, head = { line = 0, col = 1 } }]'
  );
});

test('serializeSelections goes multi-line for more than one selection', () => {
  const out = serializeSelections([
    { anchor: { line: 0, col: 0 }, head: { line: 0, col: 0 } },
    { anchor: { line: 1, col: 0 }, head: { line: 1, col: 1 } },
  ]);
  assert.equal(
    out,
    '[\n' +
      '  { anchor = { line = 0, col = 0 }, head = { line = 0, col = 0 } },\n' +
      '  { anchor = { line = 1, col = 0 }, head = { line = 1, col = 1 } },\n' +
      ']'
  );
});

test('serializeEffects covers all three effect kinds', () => {
  assert.equal(
    serializeEffects([
      { kind: 'clipboard_get' },
      { kind: 'clipboard_set', text: 'a\n', linewise: true },
      { kind: 'host_command', name: 'goToLine', args: [] },
    ]),
    '[{ kind = "clipboard_get" }, ' +
      '{ kind = "clipboard_set", text = "a\\n", linewise = true }, ' +
      '{ kind = "host_command", name = "goToLine", args = [] }]'
  );
});

const SAMPLE_FILE = `# a header comment

[[case]]
label = "area:first"
lines = ["abc"]
selections = [{ anchor = { line = 0, col = 0 }, head = { line = 0, col = 0 } }]
keys = "<Right>"

[case.expect]
lines = ["abc"]
mode = "insert"
selections = [{ anchor = { line = 0, col = 1 }, head = { line = 0, col = 1 } }]

[[case]]
label = "area:second"
lines = ["x"]
keys = "<Right>"

[case.expect]
lines = ["x"]
mode = "insert"
selections = [{ anchor = { line = 0, col = 1 }, head = { line = 0, col = 1 } }]
effects = [{ kind = "clipboard_get" }]
`;

test('rewriteExpect only touches the fields passed, on the labelled case only', () => {
  const out = rewriteExpect(SAMPLE_FILE, 'area:first', {
    mode: 'select',
    selections: [
      { anchor: { line: 0, col: 0 }, head: { line: 0, col: 1 } },
      { anchor: { line: 0, col: 2 }, head: { line: 0, col: 3 } },
    ],
  });
  // `lines` on the first case is untouched (not passed), and the second
  // case's whole block, including its `effects` field, is untouched too.
  assert.match(out, /label = "area:first"[\s\S]*?\[case\.expect\]\nlines = \["abc"\]\nmode = "select"/);
  assert.match(out, /selections = \[\n {2}\{ anchor = \{ line = 0, col = 0 \}, head = \{ line = 0, col = 1 \} \},\n {2}\{ anchor = \{ line = 0, col = 2 \}, head = \{ line = 0, col = 3 \} \},\n\]/);
  assert.match(out, /label = "area:second"[\s\S]*?effects = \[\{ kind = "clipboard_get" \}\]/);
});

test('rewriteExpect leaves the file untouched when expect has no fields to change', () => {
  assert.equal(rewriteExpect(SAMPLE_FILE, 'area:first', {}), SAMPLE_FILE);
});

test('rewriteExpect throws on a label that is not in the file', () => {
  assert.throws(() => rewriteExpect(SAMPLE_FILE, 'area:missing', { mode: 'select' }), /not found/);
});
