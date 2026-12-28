'use strict';

// Mirrors `quadraui-edit/tests/vscode_corpus.rs`'s `parse_keys`/`parse_token`
// grammar byte-for-byte (see `tests/corpus/README.md`'s "Key notation"):
// a `<...>` token — a named key or a single character, optionally prefixed
// `<M-...>` where `M` is any combination of `C` (Ctrl), `S` (Shift) and `A`
// (Alt) — or a bare character outside `<...>`. Parsed into the same
// `{ ctrl, shift, alt, name }` shape `toPlaywrightKey` below turns into a
// `page.keyboard.press()` combo string.

const NAMED_KEYS = {
  Right: 'ArrowRight',
  Left: 'ArrowLeft',
  Up: 'ArrowUp',
  Down: 'ArrowDown',
  Home: 'Home',
  End: 'End',
  PageUp: 'PageUp',
  PageDown: 'PageDown',
  Enter: 'Enter',
  Backspace: 'Backspace',
  BS: 'Backspace',
  Delete: 'Delete',
  Del: 'Delete',
  Tab: 'Tab',
  Escape: 'Escape',
  Esc: 'Escape',
};

/**
 * One parsed keystroke: `{ ctrl, shift, alt, name }`, `name` a Playwright
 * key name (`"ArrowLeft"`, `"Enter"`, ...) or a single literal character.
 * `kind` is `"copy"`, `"cut"`, `"paste"` for the three chords
 * `dispatchKeys` (record.js) special-cases, `"key"` otherwise.
 */
function parseToken(token) {
  const dashIdx = token.indexOf('-');
  let modsStr = '';
  let name = token;
  if (dashIdx > 0 && /^[CSA]+$/.test(token.slice(0, dashIdx))) {
    modsStr = token.slice(0, dashIdx);
    name = token.slice(dashIdx + 1);
  }
  if (name.length === 0) return null;
  const mods = {
    ctrl: modsStr.includes('C'),
    shift: modsStr.includes('S'),
    alt: modsStr.includes('A'),
  };
  if (Object.prototype.hasOwnProperty.call(NAMED_KEYS, name)) {
    return Object.assign({ name: NAMED_KEYS[name] }, mods);
  }
  if ([...name].length !== 1) return null;
  return Object.assign({ name }, mods);
}

/**
 * Parses a fixture's `keys` string into a list of parsed keystrokes, or
 * `null` if any `<...>` token names something this parser doesn't know
 * (mirrors `tests/vscode_corpus.rs::parse_keys`'s `Option` return).
 */
function parseKeys(keys) {
  const out = [];
  let i = 0;
  while (i < keys.length) {
    const c = keys[i];
    if (c !== '<') {
      out.push({ name: c, ctrl: false, shift: false, alt: false });
      i += 1;
      continue;
    }
    const close = keys.indexOf('>', i + 1);
    const token = close === -1 ? keys.slice(i + 1) : keys.slice(i + 1, close);
    const parsed = parseToken(token);
    if (!parsed) return null;
    out.push(parsed);
    i = close === -1 ? keys.length : close + 1;
  }
  return out;
}

/** A Playwright `page.keyboard.press()` combo string for one parsed keystroke. */
function toPlaywrightCombo(stroke) {
  const parts = [];
  if (stroke.ctrl) parts.push('Control');
  if (stroke.shift) parts.push('Shift');
  if (stroke.alt) parts.push('Alt');
  parts.push(stroke.name);
  return parts.join('+');
}

module.exports = { parseKeys, parseToken, toPlaywrightCombo };
