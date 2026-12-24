//! `vimfuzz`: the Rust half of the differential fuzz harness for
//! `quadraui-vim` — see `quadraui-vim/README.md`'s "Differential
//! fuzz harness" section for the full picture and how to run it, and
//! `nvim_compare.py`'s own docstring for the Neovim side and the two
//! named oracle traps it avoids.
//!
//! Two subcommands, both JSON-lines over stdin/stdout so neither needs a
//! shared file on disk:
//!
//! - `vimfuzz generate --seed <u64> --count <n>` — prints `n` generated
//!   [`case::Case`]s (see [`gen`]), one per line.
//! - `vimfuzz run` — reads [`case::Case`]s from stdin, drives each one
//!   through a fresh [`quadraui::app::EditorWidget::vim`] session, and
//!   prints one [`case::CaseResult`] per line, in the same order.
//!
//! `vimfuzz run` is the binary `nvim_compare.py` shells out to for the
//! "ours" side of the comparison; `vimfuzz generate` is also usable on
//! its own to inspect what a seed produces (`vimfuzz generate --seed 1
//! --count 20 | jq .`).

mod case;
mod gen;
mod keys;

use std::io::{self, BufRead, Write};

use case::{Case, CaseResult, RegisterContent};
use quadraui::app::{EditorInput, EditorWidget};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("generate") => generate_cmd(&args[1..]),
        Some("run") => run_cmd(),
        Some(other) => {
            eprintln!("vimfuzz: unknown subcommand {other:?} (want `generate` or `run`)");
            std::process::exit(2);
        }
        None => {
            eprintln!("vimfuzz: usage: vimfuzz generate --seed <u64> --count <n> | vimfuzz run");
            std::process::exit(2);
        }
    }
}

fn generate_cmd(args: &[String]) {
    let mut seed: u64 = 0;
    let mut count: usize = 100;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--seed" => {
                seed = args
                    .get(i + 1)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or_else(|| {
                        eprintln!("vimfuzz generate: --seed needs a u64");
                        std::process::exit(2);
                    });
                i += 2;
            }
            "--count" => {
                count = args
                    .get(i + 1)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or_else(|| {
                        eprintln!("vimfuzz generate: --count needs a usize");
                        std::process::exit(2);
                    });
                i += 2;
            }
            other => {
                eprintln!("vimfuzz generate: unknown flag {other:?}");
                std::process::exit(2);
            }
        }
    }
    let stdout = io::stdout();
    let mut out = stdout.lock();
    for case in gen::generate(seed, count) {
        writeln!(out, "{}", serde_json::to_string(&case).unwrap()).unwrap();
    }
}

fn run_cmd() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();
    for line in stdin.lock().lines() {
        let line = line.unwrap();
        if line.trim().is_empty() {
            continue;
        }
        let case: Case = serde_json::from_str(&line).unwrap_or_else(|e| {
            eprintln!("vimfuzz run: bad case JSON: {e}: {line}");
            std::process::exit(2);
        });
        let result = run_case(&case);
        writeln!(out, "{}", serde_json::to_string(&result).unwrap()).unwrap();
    }
}

/// Drives one case through a fresh [`EditorWidget::vim`] session,
/// catching a panic as a finding of its own rather than letting it take
/// the rest of the batch down — `nvim_compare.py` runs this binary once
/// per batch, not once per case, so one crashing case must not lose
/// every result after it.
fn run_case(case: &Case) -> CaseResult {
    std::panic::catch_unwind(|| run_case_inner(case)).unwrap_or_else(|payload| {
        let message = payload
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "panic (no message)".to_string());
        CaseResult {
            label: case.label.clone(),
            lines: Vec::new(),
            line: 0,
            col: 0,
            mode: String::new(),
            unnamed: None,
            panicked: Some(message),
            unsupported: false,
        }
    })
}

fn run_case_inner(case: &Case) -> CaseResult {
    let Some(parsed_keys) = keys::parse_keys(&case.keys) else {
        return CaseResult {
            label: case.label.clone(),
            lines: case.lines.clone(),
            line: case.line,
            col: case.col,
            mode: String::new(),
            unnamed: None,
            panicked: None,
            unsupported: true,
        };
    };

    let text = case.lines.join("\n");
    let mut widget = EditorWidget::vim("vimfuzz", &text);
    widget.set_viewport_size(50, 120);
    widget.update(EditorInput::place(case.line, case.col, false));
    for (key, mods) in parsed_keys {
        widget.update(EditorInput::key(key, mods));
    }

    let (line, col) = widget
        .selections()
        .map(|sels| {
            let head = sels.primary().head;
            (head.line, head.col)
        })
        .unwrap_or((0, 0));
    let unnamed = widget
        .register('"')
        .map(|(text, linewise)| RegisterContent { text, linewise });

    CaseResult {
        label: case.label.clone(),
        lines: widget.text().split('\n').map(str::to_string).collect(),
        line,
        col,
        mode: widget.mode_label(),
        unnamed,
        panicked: None,
        unsupported: false,
    }
}
