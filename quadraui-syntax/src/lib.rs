//! Tree-sitter syntax highlighting for quadraui's editor layers.
//!
//! [`Syntax`] holds one buffer's parser, tree and text. Feed it the same
//! [`quadraui_text::Edit`]s the buffer applies ([`Syntax::apply_edit`]) or
//! the buffer's new text ([`Syntax::reparse_incremental`]); either way it
//! reparses incrementally, and [`Syntax::line_highlights`] returns
//! `highlights[line] = spans`, each [`HighlightSpan`] a byte range within
//! its line named by a theme scope (`keyword`, `string`, …), never a colour.
//!
//! The crate has no UI dependency. Each grammar is a cargo feature (all on
//! by default — see [`SyntaxLanguage`]), including `sql`
//! (DerekStride/tree-sitter-sql, published as `tree-sitter-sequel`).
//!
//! # Example
//!
//! ```
//! # #[cfg(feature = "rust")] {
//! use quadraui_syntax::{Syntax, SyntaxLanguage};
//! use quadraui_text::{Edit, Pos};
//!
//! let mut syntax = Syntax::new_for_language(SyntaxLanguage::Rust);
//! syntax.apply_edit(&Edit::insert(Pos::new(0, 0), "fn main() {}")).unwrap();
//! let lines = syntax.line_highlights();
//! assert!(lines[0].iter().any(|s| s.scope == "keyword" && s.start_byte == 0));
//! # }
//! ```

#[cfg(not(any(
    feature = "rust",
    feature = "python",
    feature = "javascript",
    feature = "typescript",
    feature = "go",
    feature = "c",
    feature = "cpp",
    feature = "c-sharp",
    feature = "java",
    feature = "ruby",
    feature = "html",
    feature = "css",
    feature = "json",
    feature = "bash",
    feature = "toml",
    feature = "yaml",
    feature = "lua",
    feature = "markdown",
    feature = "latex",
    feature = "sql",
)))]
compile_error!(
    "quadraui-syntax needs at least one grammar feature (e.g. `rust`, `sql`, or the default `all-languages`)"
);

/// The tree-sitter crate this one is built on, for the tree, language and
/// [`InputEdit`](tree_sitter::InputEdit) types [`Syntax`] exposes.
pub use tree_sitter;

mod highlight;
mod language;
mod syntax;

pub use highlight::HighlightSpan;
pub use language::SyntaxLanguage;
pub use syntax::{
    invert_edit, BreadcrumbSymbol, FoldTree, ParseClock, Syntax, SyntaxCaptureInfo, SyntaxNodeInfo,
    SyntaxNodeSummary, SyntaxRangeInfo, SyntaxReparseOutcome, SyntaxStats, SystemParseClock,
    DEFAULT_PARSE_BUDGET,
};
