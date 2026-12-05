//! SQL-specific behaviour beyond the golden fixture: detection, outline
//! scopes, and a keyword set generated from the grammar.
#![cfg(feature = "sql")]

use quadraui_syntax::{Syntax, SyntaxLanguage};

#[test]
fn sql_is_detected_from_path_id_and_fence_name() {
    assert_eq!(
        SyntaxLanguage::from_path("q/report.SQL"),
        Some(SyntaxLanguage::Sql)
    );
    assert_eq!(
        SyntaxLanguage::from_language_id("sql"),
        Some(SyntaxLanguage::Sql)
    );
    assert_eq!(
        SyntaxLanguage::from_name("postgresql"),
        Some(SyntaxLanguage::Sql)
    );
    assert_eq!(SyntaxLanguage::Sql.language_id(), "sql");
}

#[test]
fn sql_top_level_scopes_name_created_objects() {
    let text = "CREATE TABLE users (id INT);\nCREATE VIEW active AS SELECT id FROM users;\n";
    let mut syntax = Syntax::new_for_language(SyntaxLanguage::Sql);
    syntax.reparse(text);
    let names: Vec<_> = syntax
        .top_level_scopes(text)
        .into_iter()
        .map(|s| (s.name, s.kind, s.line))
        .collect();
    assert_eq!(
        names,
        vec![
            ("users".to_string(), "create_table".to_string(), 0),
            ("active".to_string(), "create_view".to_string(), 1),
        ]
    );
}

#[test]
fn sql_keywords_are_highlighted_case_insensitively() {
    let text = "select id from t where x is not null";
    let mut syntax = Syntax::new_for_language(SyntaxLanguage::Sql);
    syntax.reparse(text);
    let spans = &syntax.line_highlights()[0];
    let scope_of = |word: &str| {
        let start = text.find(word).unwrap();
        spans
            .iter()
            .rev()
            .find(|s| s.start_byte == start && s.end_byte == start + word.len())
            .map(|s| s.scope.as_str())
    };
    assert_eq!(scope_of("select"), Some("keyword"));
    assert_eq!(scope_of("from"), Some("keyword"));
    assert_eq!(scope_of("where"), Some("keyword"));
    assert_eq!(scope_of("null"), Some("constant"));
}
