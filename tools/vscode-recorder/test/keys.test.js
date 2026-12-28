'use strict';

const assert = require('node:assert/strict');
const test = require('node:test');

const { parseKeys, toPlaywrightCombo } = require('../src/keys');

test('a plain named key has no modifiers', () => {
  assert.deepEqual(parseKeys('<Right>'), [{ name: 'ArrowRight', ctrl: false, shift: false, alt: false }]);
});

test('a single modifier letter holds that modifier', () => {
  assert.deepEqual(parseKeys('<C-Right>'), [{ name: 'ArrowRight', ctrl: true, shift: false, alt: false }]);
});

test('combined modifier letters hold every one named', () => {
  assert.deepEqual(parseKeys('<CSA-Down>'), [{ name: 'ArrowDown', ctrl: true, shift: true, alt: true }]);
});

test('a modified single character is a char key, not a named one', () => {
  assert.deepEqual(parseKeys('<C-c>'), [{ name: 'c', ctrl: true, shift: false, alt: false }]);
});

test('a chord is two consecutive tokens', () => {
  assert.deepEqual(parseKeys('<C-k><C-c>'), [
    { name: 'k', ctrl: true, shift: false, alt: false },
    { name: 'c', ctrl: true, shift: false, alt: false },
  ]);
});

test('a bare character outside brackets carries no modifiers', () => {
  assert.deepEqual(parseKeys('x'), [{ name: 'x', ctrl: false, shift: false, alt: false }]);
});

test('an empty keys string is zero keystrokes', () => {
  assert.deepEqual(parseKeys(''), []);
});

test('a name this parser does not know is unsupported', () => {
  assert.equal(parseKeys('<Foo>'), null);
});

test('aliases BS/Del/Esc resolve to their full named key', () => {
  assert.deepEqual(parseKeys('<BS><Del><Esc>'), [
    { name: 'Backspace', ctrl: false, shift: false, alt: false },
    { name: 'Delete', ctrl: false, shift: false, alt: false },
    { name: 'Escape', ctrl: false, shift: false, alt: false },
  ]);
});

test('toPlaywrightCombo orders modifiers Control, Shift, Alt before the key', () => {
  assert.equal(
    toPlaywrightCombo({ name: 'ArrowRight', ctrl: true, shift: true, alt: true }),
    'Control+Shift+Alt+ArrowRight'
  );
});

test('toPlaywrightCombo with no modifiers is just the key name', () => {
  assert.equal(toPlaywrightCombo({ name: 'x', ctrl: false, shift: false, alt: false }), 'x');
});
