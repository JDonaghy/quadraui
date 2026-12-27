//! The JSON-lines shapes `vimfuzz generate`/`vimfuzz run` speak, and that
//! `nvim_compare.py` reads/writes on the Neovim side of the same case —
//! see that file's own docstring for the comparison this crate's output
//! feeds.

use serde::{Deserialize, Serialize};

/// One fuzz case: a starting buffer, a starting cursor position, and a
/// key sequence in `tools/vimfuzz/src/keys.rs`'s notation. `label`
/// identifies the case in a mismatch report; it carries no meaning to
/// either side that runs it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Case {
    pub label: String,
    pub lines: Vec<String>,
    pub line: usize,
    pub col: usize,
    pub keys: String,
}

/// A register's content, as `vimfuzz run` reads it back from
/// `EditorWidget::register` and `nvim_compare.py` reads it back from
/// `getreg`/`getregtype`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterContent {
    pub text: String,
    pub linewise: bool,
}

/// One case's outcome, from whichever side ran it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaseResult {
    pub label: String,
    pub lines: Vec<String>,
    pub line: usize,
    pub col: usize,
    pub mode: String,
    /// The unnamed register's content (`'"'`) after the case's keys ran,
    /// or `None` if it was never written.
    pub unnamed: Option<RegisterContent>,
    /// Set instead of every other field above (which are left at their
    /// defaults) when running the case panicked — a crash is itself a
    /// finding, not a run this tool can also report a mismatched
    /// text/cursor/mode for.
    #[serde(default)]
    pub panicked: Option<String>,
    /// `None` when `keys` used notation outside `tools/vimfuzz/src/keys.rs`'s
    /// vocabulary — the case was never run at all.
    #[serde(default)]
    pub unsupported: bool,
}
