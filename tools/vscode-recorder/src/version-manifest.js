'use strict';

// Reads/writes `tests/corpus/VSCODE_RECORDER.toml`'s `monaco_editor_version`
// and `date` fields. Pure string functions so `record.js` can decide, without
// touching the filesystem, whether a `--write` run that found zero fixture
// diffs still needs to bump the manifest (the pinned `monaco-editor` version
// changed) or should leave it untouched (re-running against an unchanged
// version must give no diff).

/** Extracts `monaco_editor_version`'s value from a manifest file's text, or `null` if absent. */
function recordedMonacoVersion(manifestText) {
  const m = manifestText.match(/^monaco_editor_version = "(.*)"$/m);
  return m ? m[1] : null;
}

/** Whether `manifestText`'s recorded version differs from `pinnedVersion`. */
function versionDiffers(manifestText, pinnedVersion) {
  return recordedMonacoVersion(manifestText) !== pinnedVersion;
}

/** Returns `manifestText` with `monaco_editor_version` set to `pinnedVersion` and `date` set to `today`. */
function withUpdatedVersion(manifestText, pinnedVersion, today) {
  return manifestText
    .replace(/^monaco_editor_version = ".*"$/m, `monaco_editor_version = "${pinnedVersion}"`)
    .replace(/^date = ".*"$/m, `date = "${today}"`);
}

module.exports = {
  recordedMonacoVersion,
  versionDiffers,
  withUpdatedVersion,
};
