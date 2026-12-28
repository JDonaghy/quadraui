'use strict';

const assert = require('node:assert/strict');
const test = require('node:test');

const { recordedMonacoVersion, versionDiffers, withUpdatedVersion } = require('../src/version-manifest');

const SAMPLE = 'monaco_editor_version = "0.58.0"\ndate = "2026-12-28"\n';

test('recordedMonacoVersion reads the pinned version out of the manifest text', () => {
  assert.equal(recordedMonacoVersion(SAMPLE), '0.58.0');
});

test('recordedMonacoVersion returns null when the field is missing', () => {
  assert.equal(recordedMonacoVersion('date = "2026-12-28"\n'), null);
});

test('versionDiffers is false when the recorded version matches the pinned one', () => {
  assert.equal(versionDiffers(SAMPLE, '0.58.0'), false);
});

test('versionDiffers is true when the pinned version has moved on', () => {
  assert.equal(versionDiffers(SAMPLE, '0.59.0'), true);
});

test('withUpdatedVersion bumps both fields', () => {
  const updated = withUpdatedVersion(SAMPLE, '0.59.0', '2027-01-01');
  assert.equal(updated, 'monaco_editor_version = "0.59.0"\ndate = "2027-01-01"\n');
});

test('withUpdatedVersion leaves surrounding text untouched', () => {
  const withComment = `# header\n${SAMPLE}`;
  const updated = withUpdatedVersion(withComment, '0.58.0', '2027-01-01');
  assert.equal(updated, '# header\nmonaco_editor_version = "0.58.0"\ndate = "2027-01-01"\n');
});
