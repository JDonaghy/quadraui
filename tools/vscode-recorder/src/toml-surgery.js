'use strict';

// Rewrites a corpus file's `[case.expect]` fields in place without a
// full TOML parse/reserialize round trip, so every comment (`# source:
// ...`, the file's own header, `KNOWN_DEVIATIONS` provenance notes) and
// every field this tool doesn't touch (`label`, `setup`, `paste`, `regs`)
// survives byte-for-byte. Each case's own `expect` block only ever holds
// single-line scalars/arrays except `selections`, which goes multi-line
// once it holds more than one entry — see `tests/corpus/README.md`; the
// serializers below match that convention so a diff this tool makes reads
// the same as a hand-written one.

/** TOML-quotes `s`, escaping `\`, `"` and control characters `\n`/`\t`/`\r`. */
function quoteString(s) {
  let out = '"';
  for (const ch of s) {
    if (ch === '\\') out += '\\\\';
    else if (ch === '"') out += '\\"';
    else if (ch === '\n') out += '\\n';
    else if (ch === '\t') out += '\\t';
    else if (ch === '\r') out += '\\r';
    else out += ch;
  }
  return out + '"';
}

function serializeLines(lines) {
  return `[${lines.map(quoteString).join(', ')}]`;
}

function serializeSelection(sel) {
  return (
    `{ anchor = { line = ${sel.anchor.line}, col = ${sel.anchor.col} }, ` +
    `head = { line = ${sel.head.line}, col = ${sel.head.col} } }`
  );
}

function serializeSelections(sels) {
  if (sels.length <= 1) {
    return `[${sels.map(serializeSelection).join(', ')}]`;
  }
  const body = sels.map((s) => `  ${serializeSelection(s)},`).join('\n');
  return `[\n${body}\n]`;
}

function serializeEffect(effect) {
  switch (effect.kind) {
    case 'clipboard_get':
      return '{ kind = "clipboard_get" }';
    case 'clipboard_set':
      return `{ kind = "clipboard_set", text = ${quoteString(effect.text)}, linewise = ${effect.linewise} }`;
    case 'host_command':
      return (
        `{ kind = "host_command", name = ${quoteString(effect.name)}, ` +
        `args = [${(effect.args || []).map(quoteString).join(', ')}] }`
      );
    default:
      throw new Error(`unknown effect kind ${JSON.stringify(effect.kind)}`);
  }
}

function serializeEffects(effects) {
  return `[${effects.map(serializeEffect).join(', ')}]`;
}

/**
 * Finds `fieldName`'s `fieldName = <value>` line within `text` (a
 * `[case.expect]` block's own substring) and returns `{ start, end }`
 * byte offsets spanning from `fieldName` to the end of its value,
 * tracking `[]`/`{}` nesting and quoted-string escapes so a multi-line
 * array (`selections`) or a value containing `]`/`}` inside a quoted
 * string doesn't truncate early. Returns `null` if the field isn't
 * present (callers treat that as "nothing to update" — `regs` and
 * `effects` are optional fields this tool never adds, only corrects).
 */
function findFieldSpan(text, fieldName) {
  const re = new RegExp(`(^|\\n)${fieldName} = `);
  const m = re.exec(text);
  if (!m) return null;
  const fieldStart = m.index + m[1].length;
  const valueStart = m.index + m[0].length;
  const isBracketed = text[valueStart] === '[' || text[valueStart] === '{';
  let i = valueStart;
  let depth = 0;
  let inString = false;
  for (; i < text.length; i += 1) {
    const ch = text[i];
    if (inString) {
      if (ch === '\\') i += 1;
      else if (ch === '"') inString = false;
      continue;
    }
    if (ch === '"') {
      inString = true;
    } else if (!isBracketed && ch === '\n') {
      // A bare scalar (e.g. `mode = "insert"`) ends at the newline.
      break;
    } else if (ch === '[' || ch === '{') {
      depth += 1;
    } else if (ch === ']' || ch === '}') {
      depth -= 1;
      if (depth === 0) {
        i += 1;
        break;
      }
    }
  }
  return { start: fieldStart, end: i };
}

/**
 * Replaces `fieldName`'s value within `blockText` with `newValueText`,
 * leaving everything else (including any trailing comment on the same
 * line — none of this corpus's fields carry one) untouched. Returns
 * `blockText` unchanged if `fieldName` isn't present.
 */
function replaceField(blockText, fieldName, newValueText) {
  const span = findFieldSpan(blockText, fieldName);
  if (!span) return blockText;
  return (
    blockText.slice(0, span.start) +
    `${fieldName} = ${newValueText}` +
    blockText.slice(span.end)
  );
}

/**
 * Locates fixture `label`'s own `[case.expect]` block within `fileText`
 * and returns `{ start, end, text }` (`start`/`end` byte offsets of the
 * block's body, `text` its own substring) so a caller can
 * `replaceField`/`replaceExpectBlock` it. Throws if `label` isn't found —
 * every label this tool looks up came from parsing the same file, so a
 * miss means the file changed between parse and write.
 */
function findExpectBlock(fileText, label) {
  const labelLine = `label = ${quoteString(label)}`;
  const labelIdx = fileText.indexOf(labelLine);
  if (labelIdx === -1) {
    throw new Error(`label ${JSON.stringify(label)} not found while rewriting`);
  }
  const expectMarker = '\n[case.expect]\n';
  const expectIdx = fileText.indexOf(expectMarker, labelIdx);
  if (expectIdx === -1) {
    throw new Error(`label ${JSON.stringify(label)} has no [case.expect] block`);
  }
  const bodyStart = expectIdx + expectMarker.length;
  const nextCase = fileText.indexOf('\n[[case]]', bodyStart);
  const bodyEnd = nextCase === -1 ? fileText.length : nextCase + 1;
  return { start: bodyStart, end: bodyEnd, text: fileText.slice(bodyStart, bodyEnd) };
}

/**
 * Rewrites fixture `label`'s `expect.lines`/`expect.selections`/
 * `expect.mode`/`expect.effects` to `expect`'s values, touching only the
 * fields present on `expect` — a caller passes just the ones that
 * actually differ (record.js's own diff already knows which), so an
 * untouched field keeps its exact original text (including whichever of
 * the two valid `lines`/`selections` layouts — single-line or one-entry-
 * per-line — it was already written in).
 */
function rewriteExpect(fileText, label, expect) {
  const block = findExpectBlock(fileText, label);
  let body = block.text;
  if (expect.lines !== undefined) body = replaceField(body, 'lines', serializeLines(expect.lines));
  if (expect.mode !== undefined) body = replaceField(body, 'mode', quoteString(expect.mode));
  if (expect.selections !== undefined) {
    body = replaceField(body, 'selections', serializeSelections(expect.selections));
  }
  if (expect.effects !== undefined) {
    body = replaceField(body, 'effects', serializeEffects(expect.effects));
  }
  return fileText.slice(0, block.start) + body + fileText.slice(block.end);
}

module.exports = {
  quoteString,
  serializeLines,
  serializeSelections,
  serializeEffects,
  findFieldSpan,
  replaceField,
  findExpectBlock,
  rewriteExpect,
};
