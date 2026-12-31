//! Reproduces the slow-key measurements that motivated `Syntax::parse_budget`
//! (hand-written Rust, a TypeScript-shaped pathological paste, and generated
//! repeated-function fixtures — the same shapes as the issue's own table),
//! with and without the budget, so the fix's actual effect on worst-case key
//! latency is measured here rather than only asserted.
//!
//! `#[ignore]`: wall-clock measurements, not a correctness check — run
//! explicitly and in release mode for numbers that mean anything:
//! `cargo test --release -p quadraui-syntax --test parse_budget_benchmark -- --ignored --nocapture`.
#![cfg(all(feature = "rust", feature = "typescript"))]

use quadraui_syntax::{Syntax, SyntaxLanguage, DEFAULT_PARSE_BUDGET};
use std::time::{Duration, Instant};

/// `tests/fixtures/rust.rs`, repeated until it reaches roughly `target_kb`
/// kilobytes — the hand-written-Rust row of the issue's table, at a
/// comparable scale (the issue's own fixture was 185 KB), without checking
/// in a huge binary fixture of real-world code.
fn hand_written_rust(target_kb: usize) -> String {
    let unit = include_str!("fixtures/rust.rs");
    let mut text = String::new();
    while text.len() < target_kb * 1024 {
        text.push_str(unit);
    }
    text
}

/// `tests/fixtures/typescript.ts`, repeated to roughly `target_kb` —
/// the issue's `quadraui-node/js/app/nodes.ts` row, at a comparable scale
/// (131 KB there).
fn hand_written_typescript(target_kb: usize) -> String {
    let unit = include_str!("fixtures/typescript.ts");
    let mut text = String::new();
    while text.len() < target_kb * 1024 {
        text.push_str(unit);
    }
    text
}

/// The issue's own generated fixture: `fn f(x: u32) -> u32 { let y = x + 1; y }`
/// repeated `count` times, one function per line.
fn generated_rust_functions(count: usize) -> String {
    "fn f(x: u32) -> u32 { let y = x + 1; y }\n".repeat(count)
}

/// Times one `reparse_incremental` call that turns `before` into `after`,
/// starting from a syntax already parsed on `before`. `budget` is applied
/// to the syntax before the timed call; `None` reproduces the unbounded
/// pre-fix behaviour.
fn time_one_edit(
    language: SyntaxLanguage,
    before: &str,
    after: &str,
    budget: Option<Duration>,
) -> Duration {
    let mut syntax = Syntax::new_for_language(language);
    // The initial parse is never the one being measured; disable the
    // budget for it so a slow first parse of a large fixture doesn't
    // consume the only progress this function is timing.
    syntax.set_parse_budget(None);
    syntax.reparse_incremental(before);
    syntax.set_parse_budget(budget);
    let start = Instant::now();
    syntax.reparse_incremental(after);
    start.elapsed()
}

fn report(label: &str, before_fix: Duration, after_fix: Duration) {
    println!(
        "{label:<55} unbounded: {:>8.2?}   budgeted: {:>8.2?}",
        before_fix, after_fix
    );
}

#[test]
#[ignore = "wall-clock benchmark — run explicitly with --release --ignored --nocapture"]
fn report_the_issue_s_before_after_table() {
    println!();
    println!(
        "DEFAULT_PARSE_BUDGET = {DEFAULT_PARSE_BUDGET:?} (the \"after\" column below caps at roughly this, however slow \"unbounded\" is)"
    );

    // Hand-written Rust, ~185 KB: typing valid code, then a lone `<`
    // dropped mid-file (tree-sitter's error-recovery trigger).
    let rust = hand_written_rust(185);
    let mid = rust.len() / 2;
    let rust_with_stray_lt = format!("{}<{}", &rust[..mid], &rust[mid..]);
    report(
        "Hand-written Rust, 185 KB: valid edit",
        time_one_edit(SyntaxLanguage::Rust, &rust, &format!("{rust} "), None),
        time_one_edit(
            SyntaxLanguage::Rust,
            &rust,
            &format!("{rust} "),
            Some(DEFAULT_PARSE_BUDGET),
        ),
    );
    report(
        "Hand-written Rust, 185 KB: `<` mid-file",
        time_one_edit(SyntaxLanguage::Rust, &rust, &rust_with_stray_lt, None),
        time_one_edit(
            SyntaxLanguage::Rust,
            &rust,
            &rust_with_stray_lt,
            Some(DEFAULT_PARSE_BUDGET),
        ),
    );

    // `nodes.ts`-shaped TypeScript, ~131 KB: `(((` pasted at the top.
    let ts = hand_written_typescript(131);
    let ts_with_parens = format!("((({ts}");
    report(
        "TypeScript, 131 KB: `(((` at the top",
        time_one_edit(SyntaxLanguage::TypeScript, &ts, &ts_with_parens, None),
        time_one_edit(
            SyntaxLanguage::TypeScript,
            &ts,
            &ts_with_parens,
            Some(DEFAULT_PARSE_BUDGET),
        ),
    );

    // 500 one-line Rust functions, ~20 KB: `xxxx` typed at the top.
    let fns_500 = generated_rust_functions(500);
    let fns_500_edit = format!("xxxx{fns_500}");
    report(
        "500 one-line Rust functions, ~20 KB: `xxxx` at the top",
        time_one_edit(SyntaxLanguage::Rust, &fns_500, &fns_500_edit, None),
        time_one_edit(
            SyntaxLanguage::Rust,
            &fns_500,
            &fns_500_edit,
            Some(DEFAULT_PARSE_BUDGET),
        ),
    );

    // 2,000 one-line Rust functions, ~80 KB: one `x` typed at the top.
    let fns_2000 = generated_rust_functions(2000);
    let fns_2000_edit = format!("x{fns_2000}");
    report(
        "2,000 one-line Rust functions, ~80 KB: one `x` at the top",
        time_one_edit(SyntaxLanguage::Rust, &fns_2000, &fns_2000_edit, None),
        time_one_edit(
            SyntaxLanguage::Rust,
            &fns_2000,
            &fns_2000_edit,
            Some(DEFAULT_PARSE_BUDGET),
        ),
    );
    println!();
}
