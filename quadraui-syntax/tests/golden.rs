//! Golden highlight fixtures: one source file per enabled grammar under
//! `tests/fixtures/`, its expected per-line spans under `tests/golden/`.
//!
//! Each golden lists every line of the fixture followed by that line's
//! spans (`start..end scope "covered text"`), so a diff shows exactly which
//! token gained, lost or changed scope. After an intentional query or
//! grammar change, regenerate with
//! `QUADRAUI_SYNTAX_BLESS=1 cargo test -p quadraui-syntax --test golden`
//! and review the diff.

use std::fmt::Write as _;
use std::path::PathBuf;

use quadraui_syntax::{Syntax, SyntaxLanguage};

fn render(text: &str, syntax: &Syntax) -> String {
    let lines = syntax.line_highlights();
    let mut out = String::new();
    for (index, (line, spans)) in text.split('\n').zip(&lines).enumerate() {
        let sep = if line.is_empty() { "" } else { " " };
        writeln!(out, "{index:>3}|{sep}{line}").unwrap();
        for span in spans {
            writeln!(
                out,
                "      {}..{} {} {:?}",
                span.start_byte,
                span.end_byte,
                span.scope,
                &line[span.start_byte..span.end_byte]
            )
            .unwrap();
        }
    }
    out
}

fn check(fixture: &str, golden: &str, expected: SyntaxLanguage) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests");
    let text = std::fs::read_to_string(dir.join("fixtures").join(fixture))
        .unwrap_or_else(|e| panic!("reading fixture {fixture}: {e}"));

    let mut syntax = Syntax::new_from_path(Some(fixture))
        .unwrap_or_else(|| panic!("{fixture}: no language detected from its path"));
    assert_eq!(syntax.language(), expected, "{fixture}: detected language");
    syntax.reparse(&text);
    let lines = syntax.line_highlights();
    assert_eq!(
        lines.len(),
        text.split('\n').count(),
        "{fixture}: one span list per line"
    );
    assert!(
        lines.iter().any(|spans| !spans.is_empty()),
        "{fixture}: the highlight query matched nothing"
    );

    let actual = render(&text, &syntax);
    let golden_path = dir.join("golden").join(golden);
    if std::env::var_os("QUADRAUI_SYNTAX_BLESS").is_some() {
        std::fs::write(&golden_path, &actual).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&golden_path).unwrap_or_else(|e| {
        panic!("reading {golden}: {e} (run with QUADRAUI_SYNTAX_BLESS=1 to create it)")
    });
    assert!(
        actual == want,
        "{fixture}: highlights differ from {golden}; rerun with \
         QUADRAUI_SYNTAX_BLESS=1 and review the diff.\n--- actual ---\n{actual}"
    );
}

macro_rules! golden {
    ($($feature:literal, $name:ident, $fixture:literal, $lang:ident;)*) => {$(
        #[cfg(feature = $feature)]
        #[test]
        fn $name() {
            check($fixture, concat!(stringify!($name), ".golden"), SyntaxLanguage::$lang);
        }
    )*};
}

golden! {
    "rust", rust, "rust.rs", Rust;
    "python", python, "python.py", Python;
    "javascript", javascript, "javascript.js", JavaScript;
    "typescript", typescript, "typescript.ts", TypeScript;
    "typescript", tsx, "tsx.tsx", TypeScriptReact;
    "go", go, "go.go", Go;
    "c", c, "c.c", C;
    "cpp", cpp, "cpp.cpp", Cpp;
    "c-sharp", csharp, "csharp.cs", CSharp;
    "java", java, "java.java", Java;
    "ruby", ruby, "ruby.rb", Ruby;
    "html", html, "html.html", Html;
    "css", css, "css.css", Css;
    "json", json, "json.json", Json;
    "bash", bash, "bash.sh", Bash;
    "toml", toml, "toml.toml", Toml;
    "yaml", yaml, "yaml.yaml", Yaml;
    "lua", lua, "lua.lua", Lua;
    "markdown", markdown, "markdown.md", Markdown;
    "latex", latex, "latex.tex", Latex;
    "sql", sql, "sql.sql", Sql;
}
