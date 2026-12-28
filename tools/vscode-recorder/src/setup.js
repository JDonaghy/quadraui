'use strict';

// Mirrors `quadraui-edit/tests/vscode_corpus.rs::host_context_from_setup`:
// parses a fixture's `setup` string (`editor.<name>=<value>` lines, see
// `tests/corpus/README.md`'s "Host options") into the pieces
// record.js's harness calls need — `editorOptions`/`modelOptions` for
// `window.__setup`, `languageId`, and any `commentOverrides` entries to
// apply with `window.__setCommentOverride`.

/**
 * @returns {{
 *   editorOptions: object,
 *   modelOptions: object,
 *   languageId: string | null,
 *   commentOverrides: Map<string, { line?: string, blockOpen?: string, blockClose?: string }>,
 * }}
 */
function parseSetup(setup) {
  const editorOptions = {};
  const modelOptions = {};
  let languageId = null;
  const commentOverrides = new Map();

  for (const rawLine of (setup || '').split('\n')) {
    const line = rawLine.trim();
    const rest = line.startsWith('editor.') ? line.slice('editor.'.length) : null;
    if (rest === null) continue;
    const eq = rest.indexOf('=');
    if (eq === -1) continue;
    const name = rest.slice(0, eq).trim();
    const value = rest.slice(eq + 1).trim();
    switch (true) {
      case name === 'wordSeparators':
        editorOptions.wordSeparators = value;
        break;
      case name === 'viewportRows':
        // The recorder never scrolls, so the viewport height that
        // `PageUp`/`PageDown` step by comes from the editor's own layout
        // height (`window.__setup`'s caller sizes the container for this).
        editorOptions.__viewportRows = parseInt(value, 10);
        break;
      case name === 'indentSize':
        modelOptions.indentSize = parseInt(value, 10);
        break;
      case name === 'tabSize':
        modelOptions.tabSize = parseInt(value, 10);
        break;
      case name === 'insertSpaces':
        modelOptions.insertSpaces = value === 'true';
        break;
      case name === 'languageId':
        languageId = value;
        break;
      case name.startsWith('commentOverrides.'): {
        const m = /^commentOverrides\.([^.]+)\.(line|blockOpen|blockClose)$/.exec(name);
        if (!m) break;
        const [, lang, field] = m;
        const entry = commentOverrides.get(lang) || {};
        entry[field] = value;
        commentOverrides.set(lang, entry);
        break;
      }
      default:
        break;
    }
  }

  return { editorOptions, modelOptions, languageId, commentOverrides };
}

module.exports = { parseSetup };
