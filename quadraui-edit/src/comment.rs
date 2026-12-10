//! Per-language comment-style resolution and the two-pass toggle algorithm
//! [`EditEngine`](crate::EditEngine) uses for `Ctrl+/` and the `Ctrl+K`
//! chord's `Ctrl+C`/`Ctrl+U` (add/remove line comment).
//!
//! [`comment_style_for_language`] is a built-in table from LSP language ID
//! to comment markers; [`resolve_comment_style`] layers a host's own
//! [`HostContext::comment_overrides`](crate::HostContext::comment_overrides)
//! on top of it, falling back to `#` for a language neither names.
//! [`compute_toggle_edits`] takes a block of raw line strings and the
//! resolved style and decides, in one pass, whether the whole block is
//! already commented (in which case it uncomments) or not (in which case it
//! comments) — then builds the per-line new text in a second pass.

use std::collections::HashMap;

/// A built-in language's comment markers: a `'static` line-comment prefix,
/// plus the block-comment open/close pair used when `line` is empty (a
/// block-only language like HTML or CSS).
pub struct CommentStyle {
    pub line: &'static str,
    pub block_open: &'static str,
    pub block_close: &'static str,
}

/// An owned [`CommentStyle`], for a host's runtime
/// [`HostContext::comment_overrides`](crate::HostContext::comment_overrides)
/// entry rather than the built-in table.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommentStyleOwned {
    pub line: String,
    pub block_open: String,
    pub block_close: String,
}

/// The built-in comment style for an LSP language ID, or `None` for a
/// language this table doesn't name (callers fall back to [`resolve_comment_style`]'s own default).
pub fn comment_style_for_language(lang_id: &str) -> Option<&'static CommentStyle> {
    // Grouped by comment marker for readability.
    Some(match lang_id {
        // `//` languages
        "rust" | "go" | "c" | "cpp" | "csharp" | "java" | "javascript" | "typescript"
        | "typescriptreact" | "javascriptreact" | "php" | "swift" | "kotlin" | "scala" | "dart"
        | "jsonc" | "zig" | "v" | "bicep" => {
            static S: CommentStyle = CommentStyle {
                line: "//",
                block_open: "/*",
                block_close: "*/",
            };
            &S
        }
        // `#` languages
        "python" | "ruby" | "shellscript" | "bash" | "yaml" | "toml" | "dockerfile" | "perl"
        | "r" | "makefile" | "cmake" | "nix" | "elixir" | "julia" | "fish" | "conf"
        | "gitignore" | "terraform" => {
            static S: CommentStyle = CommentStyle {
                line: "#",
                block_open: "",
                block_close: "",
            };
            &S
        }
        // `--` languages
        "lua" | "sql" | "haskell" | "elm" | "ada" => {
            static S: CommentStyle = CommentStyle {
                line: "--",
                block_open: "",
                block_close: "",
            };
            &S
        }
        // `%` languages
        "tex" | "latex" | "erlang" | "matlab" | "octave" => {
            static S: CommentStyle = CommentStyle {
                line: "%",
                block_open: "",
                block_close: "",
            };
            &S
        }
        // `;` languages
        "lisp" | "scheme" | "clojure" | "asm" => {
            static S: CommentStyle = CommentStyle {
                line: ";",
                block_open: "",
                block_close: "",
            };
            &S
        }
        // `"` languages
        "vim" => {
            static S: CommentStyle = CommentStyle {
                line: "\"",
                block_open: "",
                block_close: "",
            };
            &S
        }
        // Block-only languages (the line prefix is the block's own open marker)
        "html" | "xml" | "svg" => {
            static S: CommentStyle = CommentStyle {
                line: "",
                block_open: "<!--",
                block_close: "-->",
            };
            &S
        }
        "css" | "scss" | "less" => {
            static S: CommentStyle = CommentStyle {
                line: "",
                block_open: "/*",
                block_close: "*/",
            };
            &S
        }
        _ => return None,
    })
}

/// Resolves the comment style for `lang_id`: a `overrides` entry first, then
/// the built-in table, then a `#` line-comment fallback for a language
/// neither names.
pub fn resolve_comment_style(
    lang_id: &str,
    overrides: &HashMap<String, CommentStyleOwned>,
) -> CommentStyleOwned {
    if let Some(over) = overrides.get(lang_id) {
        return over.clone();
    }
    if let Some(s) = comment_style_for_language(lang_id) {
        return CommentStyleOwned {
            line: s.line.to_string(),
            block_open: s.block_open.to_string(),
            block_close: s.block_close.to_string(),
        };
    }
    CommentStyleOwned {
        line: "#".to_string(),
        block_open: String::new(),
        block_close: String::new(),
    }
}

/// One line's new text, produced by [`compute_toggle_edits`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentEdit {
    /// 0-based index within the `lines` slice [`compute_toggle_edits`] was
    /// given.
    pub line_idx: usize,
    /// The line's new full text (no trailing newline).
    pub new_text: String,
}

/// Computes the edits that toggle comments on `lines` (each a raw line
/// string, trailing newline optional).
///
/// Uses line comments when `line_prefix` is non-empty; otherwise wraps each
/// line with `block_open`/`block_close`. A blank (whitespace-only) line
/// never gets an edit of its own, matching every surrounding non-blank
/// line's toggle direction rather than being commented in isolation.
///
/// Returns `None` when every line is blank — there is nothing to toggle.
pub fn compute_toggle_edits(
    lines: &[&str],
    line_prefix: &str,
    block_open: &str,
    block_close: &str,
) -> Option<Vec<CommentEdit>> {
    let use_block = line_prefix.is_empty() && !block_open.is_empty();
    let prefix = if use_block { block_open } else { line_prefix };
    let suffix = if use_block {
        format!(" {block_close}")
    } else {
        String::new()
    };

    // Pass 1: the block is "already commented" only if every non-blank
    // line already carries the prefix/suffix.
    let mut all_commented = true;
    let mut has_content = false;
    for line in lines {
        let trimmed = line
            .trim_start()
            .trim_end_matches('\n')
            .trim_end_matches('\r');
        if trimmed.is_empty() {
            continue;
        }
        has_content = true;
        if !is_commented(trimmed, prefix, &suffix) {
            all_commented = false;
            break;
        }
    }
    if !has_content {
        return None;
    }

    // Pass 2: build each non-blank line's new text.
    let mut edits = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let raw = line.trim_end_matches('\n').trim_end_matches('\r');
        let ws_len = raw.len() - raw.trim_start().len();
        let indent = &raw[..ws_len];
        let rest = &raw[ws_len..];
        if rest.is_empty() {
            continue;
        }

        let new_rest = if all_commented {
            uncomment_line(rest, prefix, &suffix)
        } else {
            format!("{prefix} {rest}{suffix}")
        };

        edits.push(CommentEdit {
            line_idx: i,
            new_text: format!("{indent}{new_rest}"),
        });
    }
    Some(edits)
}

/// Whether leading-whitespace-stripped `trimmed` already carries `prefix`
/// (with or without the space a comment-out always inserts after it) and,
/// for a block comment, `suffix` too.
fn is_commented(trimmed: &str, prefix: &str, suffix: &str) -> bool {
    let prefix_space = format!("{prefix} ");
    let has_prefix = trimmed.starts_with(&prefix_space) || trimmed.starts_with(prefix);
    if !has_prefix {
        return false;
    }
    if suffix.is_empty() {
        return true;
    }
    trimmed.ends_with(suffix.trim())
}

/// Strips `prefix` (and the space after it, if present) from the start of
/// `rest`, and `suffix` (and the space before it, if present) from its end.
fn uncomment_line(rest: &str, prefix: &str, suffix: &str) -> String {
    let mut s = rest;
    let prefix_space = format!("{prefix} ");
    if let Some(stripped) = s.strip_prefix(&prefix_space) {
        s = stripped;
    } else if let Some(stripped) = s.strip_prefix(prefix) {
        s = stripped;
    }
    if !suffix.is_empty() {
        let suffix_trimmed = suffix.trim();
        if let Some(stripped) = s.strip_suffix(suffix_trimmed) {
            s = stripped.trim_end_matches(' ');
        }
    }
    s.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_table_rust() {
        let s = comment_style_for_language("rust").unwrap();
        assert_eq!(s.line, "//");
        assert_eq!(s.block_open, "/*");
    }

    #[test]
    fn built_in_table_python() {
        let s = comment_style_for_language("python").unwrap();
        assert_eq!(s.line, "#");
    }

    #[test]
    fn built_in_table_html() {
        let s = comment_style_for_language("html").unwrap();
        assert_eq!(s.line, "");
        assert_eq!(s.block_open, "<!--");
        assert_eq!(s.block_close, "-->");
    }

    #[test]
    fn built_in_table_css() {
        let s = comment_style_for_language("css").unwrap();
        assert_eq!(s.line, "");
        assert_eq!(s.block_open, "/*");
        assert_eq!(s.block_close, "*/");
    }

    #[test]
    fn built_in_table_unknown_returns_none() {
        assert!(comment_style_for_language("brainfuck").is_none());
    }

    #[test]
    fn resolve_uses_override() {
        let mut overrides = HashMap::new();
        overrides.insert(
            "rust".to_string(),
            CommentStyleOwned {
                line: "##".to_string(),
                block_open: String::new(),
                block_close: String::new(),
            },
        );
        let s = resolve_comment_style("rust", &overrides);
        assert_eq!(s.line, "##");
    }

    #[test]
    fn resolve_falls_back_to_hash() {
        let s = resolve_comment_style("unknown_lang", &HashMap::new());
        assert_eq!(s.line, "#");
    }

    #[test]
    fn toggle_comment_single_line() {
        let lines = vec!["    let x = 1;\n"];
        let edits = compute_toggle_edits(&lines, "//", "/*", "*/").unwrap();
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].new_text, "    // let x = 1;");
    }

    #[test]
    fn toggle_uncomment_single_line() {
        let lines = vec!["    // let x = 1;\n"];
        let edits = compute_toggle_edits(&lines, "//", "/*", "*/").unwrap();
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].new_text, "    let x = 1;");
    }

    #[test]
    fn toggle_comment_mixed_range() {
        let lines = vec!["  foo\n", "  // bar\n", "  baz\n"];
        let edits = compute_toggle_edits(&lines, "//", "", "").unwrap();
        // Not all lines are commented, so the whole block comments out.
        assert_eq!(edits.len(), 3);
        assert_eq!(edits[0].new_text, "  // foo");
        assert_eq!(edits[1].new_text, "  // // bar");
        assert_eq!(edits[2].new_text, "  // baz");
    }

    #[test]
    fn toggle_skips_blank_lines() {
        let lines = vec!["  foo\n", "\n", "  bar\n"];
        let edits = compute_toggle_edits(&lines, "#", "", "").unwrap();
        assert_eq!(edits.len(), 2);
        assert_eq!(edits[0].line_idx, 0);
        assert_eq!(edits[1].line_idx, 2);
    }

    #[test]
    fn toggle_all_blank_returns_none() {
        let lines = vec!["\n", "   \n", "\n"];
        assert!(compute_toggle_edits(&lines, "//", "", "").is_none());
    }

    #[test]
    fn toggle_block_comment_html() {
        let lines = vec!["  <div>\n"];
        let edits = compute_toggle_edits(&lines, "", "<!--", "-->").unwrap();
        assert_eq!(edits[0].new_text, "  <!-- <div> -->");
    }

    #[test]
    fn toggle_block_uncomment_html() {
        let lines = vec!["  <!-- <div> -->\n"];
        let edits = compute_toggle_edits(&lines, "", "<!--", "-->").unwrap();
        assert_eq!(edits[0].new_text, "  <div>");
    }

    #[test]
    fn toggle_block_comment_css() {
        let lines = vec!["  color: red;\n"];
        let edits = compute_toggle_edits(&lines, "", "/*", "*/").unwrap();
        assert_eq!(edits[0].new_text, "  /* color: red; */");
    }

    #[test]
    fn toggle_block_uncomment_css() {
        let lines = vec!["  /* color: red; */\n"];
        let edits = compute_toggle_edits(&lines, "", "/*", "*/").unwrap();
        assert_eq!(edits[0].new_text, "  color: red;");
    }

    #[test]
    fn uncomment_no_space_after_prefix() {
        let lines = vec!["//no space\n"];
        let edits = compute_toggle_edits(&lines, "//", "", "").unwrap();
        assert_eq!(edits[0].new_text, "no space");
    }

    #[test]
    fn python_comment_toggle() {
        let lines = vec!["    x = 1\n", "    y = 2\n"];
        let edits = compute_toggle_edits(&lines, "#", "", "").unwrap();
        assert_eq!(edits[0].new_text, "    # x = 1");
        assert_eq!(edits[1].new_text, "    # y = 2");
    }

    #[test]
    fn lua_comment_toggle() {
        let lines = vec!["local x = 1\n"];
        let edits = compute_toggle_edits(&lines, "--", "", "").unwrap();
        assert_eq!(edits[0].new_text, "-- local x = 1");
    }
}
