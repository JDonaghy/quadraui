//! Seeded case generator: deterministic given `--seed`, so a mismatch a
//! run finds is reproducible by rerunning the same seed (see
//! `quadraui-vim/README.md`'s harness section) rather than needing the
//! failing case saved separately. Not a serious attempt at covering
//! vim's grammar — `quadraui-vim/tests/corpus/*.toml` is that corpus;
//! this generator exists to *drive* the harness (prove the
//! `EditorWidget::vim` vs `nvim --embed` comparison itself works end to
//! end, and turn up the odd real mismatch) at a size a human can still
//! read through, not to replace the vendored corpus.

use crate::case::Case;

/// A handful of small starting buffers exercising plain text, braces,
/// indentation, and a blank line — enough for every motion/operator/text
/// object template below to land somewhere meaningful.
const BUFFERS: &[&[&str]] = &[
    &[
        "fn main() {",
        "    let foo = bar(1, \"two words\", [3, 4]);",
        "    if (foo && (bar || baz)) { return x; }",
        "",
        "  // comment line here",
        "}",
    ],
    &["the quick brown fox jumps over the lazy dog"],
    &["one", "two", "three", "four", "five"],
    &["   indented line", "no indent", ""],
];

/// `{motion}` fills one of these in a template below — cursor motions
/// alone, never themselves an edit.
const MOTIONS: &[&str] = &[
    "h", "l", "j", "k", "w", "b", "e", "0", "$", "^", "G", "gg", "{", "}", "W", "B", "E",
];

/// `{op}` fills one of these — an operator paired with `{motion}` or a
/// text object, always closed by the trailing key the template itself
/// supplies (never left pending).
const OPERATORS: &[&str] = &["d", "y", "c", ">", "<"];

/// `{textobj}` — an operator's text-object target (`:h text-objects`).
const TEXT_OBJECTS: &[&str] = &["iw", "aw", "i(", "a(", "i\"", "a\""];

/// `{word}` — plain typed text for Insert-mode templates; kept free of
/// this tool's own notation metacharacters (`<`) so it round-trips
/// through both sides' tokenizer unchanged.
const WORDS: &[&str] = &["xyz", "hi", "Z", "ab12"];

/// One whole-case template, `{motion}`/`{op}`/`{textobj}`/`{word}`/`{count}`
/// filled in by [`Generator::next`]. Every template leaves the engine in
/// a stable mode (Normal or Insert, never a dangling operator-pending or
/// `f`/`t` wait) so [`crate::nvim`]'s mode comparison means something.
const TEMPLATES: &[&str] = &[
    "{motion}",
    "{count}{motion}",
    "{op}{motion}",
    // Vim's linewise-doubling convention (`dd`, `yy`, `>>`, `<<`) needs
    // the *same* operator twice, never a pair of different ones (which
    // real vim treats as a motion error, not a second operator) — spelt
    // out rather than built from `{op}` twice so this generator can't
    // produce the mismatched pair.
    "dd",
    "yy",
    ">>",
    "<<",
    "cc{word}<Esc>",
    "{op}{textobj}",
    "x",
    "{count}x",
    "D",
    "Y",
    "p",
    "P",
    "~",
    "J",
    "i{word}<Esc>",
    "a{word}<Esc>",
    "o{word}<Esc>",
    "O{word}<Esc>",
    "A{word}<Esc>",
    "I{word}<Esc>",
    "yy{motion}p",
    "dd{motion}p",
    "v{motion}d",
    "V{motion}y",
    "u",
    "ddu",
];

/// A tiny deterministic PRNG (xorshift64*) — not cryptographic, just
/// reproducible across platforms/Rust versions from the same `--seed`,
/// which `rand`'s own default generator doesn't promise and this tool
/// doesn't need.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        // xorshift64* is undefined at a zero state; any nonzero odd
        // constant restores it without favoring one seed's output over
        // another's.
        Self(seed ^ 0x9E3779B97F4A7C15)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

/// Builds `count` [`Case`]s from `seed` — the same `(seed, count)` always
/// produces the same cases, in the same order.
pub fn generate(seed: u64, count: usize) -> Vec<Case> {
    let mut rng = Rng::new(seed);
    (0..count)
        .map(|i| {
            let lines: Vec<String> = rng.pick(BUFFERS).iter().map(|s| s.to_string()).collect();
            let line = rng.below(lines.len());
            let col_bound = lines[line].chars().count().max(1);
            let col = rng.below(col_bound);
            let template = rng.pick(TEMPLATES);
            let keys = fill_template(template, &mut rng);
            Case {
                label: format!("seed{seed}:{i}"),
                lines,
                line,
                col,
                keys,
            }
        })
        .collect()
}

fn fill_template(template: &str, rng: &mut Rng) -> String {
    let mut out = String::new();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '{' {
            out.push(c);
            continue;
        }
        let name: String = chars.by_ref().take_while(|&c2| c2 != '}').collect();
        match name.as_str() {
            "motion" => out.push_str(rng.pick(MOTIONS)),
            "op" => out.push_str(rng.pick(OPERATORS)),
            "textobj" => out.push_str(rng.pick(TEXT_OBJECTS)),
            "word" => out.push_str(rng.pick(WORDS)),
            "count" => out.push_str(&(2 + rng.below(3)).to_string()),
            other => out.push_str(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_seed_is_reproducible() {
        let a = generate(42, 50);
        let b = generate(42, 50);
        assert_eq!(
            a.iter().map(|c| &c.keys).collect::<Vec<_>>(),
            b.iter().map(|c| &c.keys).collect::<Vec<_>>()
        );
    }

    #[test]
    fn different_seeds_tend_to_differ() {
        let a = generate(1, 50);
        let b = generate(2, 50);
        assert_ne!(
            a.iter().map(|c| &c.keys).collect::<Vec<_>>(),
            b.iter().map(|c| &c.keys).collect::<Vec<_>>()
        );
    }

    #[test]
    fn every_case_parses_under_this_tools_own_key_notation() {
        for case in generate(7, 200) {
            assert!(
                crate::keys::parse_keys(&case.keys).is_some(),
                "template produced unparseable keys: {:?}",
                case.keys
            );
        }
    }

    #[test]
    fn the_starting_column_is_in_bounds_for_every_generated_case() {
        for case in generate(9, 200) {
            let line_len = case.lines[case.line].chars().count();
            assert!(case.col <= line_len.max(1));
        }
    }
}
