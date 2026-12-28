'use strict';

const assert = require('node:assert/strict');
const test = require('node:test');

const { parseSetup } = require('../src/setup');

test('an empty setup produces every default empty/unset', () => {
  const result = parseSetup('');
  assert.deepEqual(result.editorOptions, {});
  assert.deepEqual(result.modelOptions, {});
  assert.equal(result.languageId, null);
  assert.equal(result.commentOverrides.size, 0);
});

test('tabSize/indentSize/insertSpaces become model options, not editor options', () => {
  const result = parseSetup('editor.tabSize=2\neditor.indentSize=2\neditor.insertSpaces=false');
  assert.deepEqual(result.modelOptions, { tabSize: 2, indentSize: 2, insertSpaces: false });
  assert.deepEqual(result.editorOptions, {});
});

test('wordSeparators becomes an editor option', () => {
  const result = parseSetup('editor.wordSeparators=.,');
  assert.deepEqual(result.editorOptions, { wordSeparators: '.,' });
});

test('viewportRows is stashed under __viewportRows for the harness layout step', () => {
  const result = parseSetup('editor.viewportRows=10');
  assert.equal(result.editorOptions.__viewportRows, 10);
});

test('languageId is read as-is', () => {
  assert.equal(parseSetup('editor.languageId=rust').languageId, 'rust');
});

test('commentOverrides.<lang>.<field> groups by language', () => {
  const result = parseSetup('editor.languageId=rust\neditor.commentOverrides.rust.line=##');
  assert.deepEqual(Object.fromEntries(result.commentOverrides), { rust: { line: '##' } });
});

test('an unrecognised editor.<name> line is ignored, not rejected', () => {
  const result = parseSetup('editor.somethingFuture=yes\neditor.languageId=rust');
  assert.equal(result.languageId, 'rust');
});

test('a line not starting with editor. is ignored', () => {
  const result = parseSetup('not.an.editor.line=1');
  assert.deepEqual(result.editorOptions, {});
});
