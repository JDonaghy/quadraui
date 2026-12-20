//! Per-item `/`-style search: the same `vim_regex` pattern semantics
//! `search`'s buffer-wide `n`/`N`/`*`/`#` use (`\c`/`\C`, `'ignorecase'`/
//! `'smartcase'`, wrapping), run over a host-owned flat sequence of items
//! instead of a [`quadraui_text::TextBuffer`]'s lines.
//!
//! A host holding non-text items — spreadsheet cells, table rows, tree
//! labels — renders each one to a `&str` and hands the whole sequence to
//! [`find_item_match`], in whatever order it wants matches to follow
//! (row-major, column-major, its own traversal order): the order of
//! `items` *is* the search order, and wrapping is just "run off the end,
//! restart at the beginning" over that same order. Nothing here assumes a
//! grid — a flat `Vec<String>` of cell/row/label text is enough, and the
//! host is free to rebuild that sequence in a different order (column-
//! major instead of row-major) between searches.
//!
//! [`ItemMatcher`] compiles a pattern once (translating `\c`/`\C` and
//! applying `'ignorecase'`/`'smartcase'` exactly the way
//! [`crate::vim_regex::compile_with_keyword_class`] always has) and reuses
//! it across every item, the same economy the buffer-wide engine gets from
//! compiling once per search rather than once per line.
//!
//! `*`/`#`'s own "pattern from what's under the cursor" has no literal
//! cursor position here — [`pattern_for_item_text`] builds the same
//! word-bounded literal pattern from a *whole item's* text instead, which
//! a host calls with whatever item is currently selected/focused.
//!
//! Search highlights are not a new decoration kind: the existing
//! `quadraui_editor::decorations::RangeLayer<T>` is keyed by a
//! `quadraui_text::Range`, whose `Pos` is already just `(line, col)` — a
//! host represents "item `i`, bytes `start..end`" as
//! `Range::new(Pos::new(i, start), Pos::new(i, end))` and pushes it into
//! its own `search_matches` layer exactly like a line-based host does, with
//! no new API on that side.

use crate::vim_regex::{self, Compiled};

/// One match within one item of a host's sequence: `item` is that
/// sequence's index (in whatever order the host iterates it — row-major,
/// column-major, …); `start`/`end` are the half-open byte range into that
/// item's own text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemMatch {
    pub item: usize,
    pub start: usize,
    pub end: usize,
}

/// A pattern compiled once and reused across every item in a sequence —
/// the per-item analogue of [`crate::vim_regex::Compiled`].
pub struct ItemMatcher {
    compiled: Compiled,
}

impl ItemMatcher {
    /// Compiles `pattern`, applying `'ignorecase'`/`'smartcase'` the same
    /// way the buffer-wide engine does (a `\c`/`\C` inside the pattern
    /// always overrides both). `smartcase_applies` is `false` for a
    /// pattern built from [`pattern_for_item_text`] — `*`/`#`'s own rule
    /// is to never consult `'smartcase'` (`:h 'smartcase'`) — and `true`
    /// for anything the host's user actually typed.
    pub fn new(
        pattern: &str,
        ignorecase: bool,
        smartcase: bool,
        smartcase_applies: bool,
    ) -> Result<Self, String> {
        let compiled = vim_regex::compile_with_keyword_class(
            pattern,
            ignorecase,
            smartcase,
            smartcase_applies,
            "",
            None,
            ("0-9A-Za-z_", "A-Za-z_"),
            true,
        )?;
        Ok(Self { compiled })
    }

    /// Every non-overlapping match in `text` — one item's rendered text —
    /// as half-open byte ranges, for a host's own per-item highlight pass
    /// (e.g. pushed into a `RangeLayer` as described in the module docs).
    pub fn item_matches(&self, text: &str) -> Vec<(usize, usize)> {
        self.compiled.match_spans(text)
    }

    /// Does `text` match at all?
    pub fn is_match(&self, text: &str) -> bool {
        self.compiled.is_match(text)
    }
}

/// One [`find_item_match`] outcome: a landing match (`wrapped` when it
/// only exists because the search continued from the other end of the
/// sequence), every match existing but none in the requested direction
/// without wrapping, or no match anywhere in `items` at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemHit {
    Found {
        item_match: ItemMatch,
        wrapped: bool,
    },
    NoMatchInDirection,
    NoMatchAtAll,
}

/// The next/previous match of `matcher` across `items`, searching
/// `forward` from (or backward from) `from` — `(item index, byte offset)`
/// into that item's text — and wrapping around the whole sequence when
/// `wrapscan` allows it. Strictly after (forward) / strictly before
/// (backward) `from`, never on it, the same rule the buffer engine's
/// `n`/`N` use — repeating a search never re-lands on the match it's
/// already sitting on.
pub fn find_item_match<S: AsRef<str>>(
    items: &[S],
    matcher: &ItemMatcher,
    from: (usize, usize),
    forward: bool,
    wrapscan: bool,
) -> ItemHit {
    let all: Vec<ItemMatch> = items
        .iter()
        .enumerate()
        .flat_map(|(item, text)| {
            matcher
                .item_matches(text.as_ref())
                .into_iter()
                .map(move |(start, end)| ItemMatch { item, start, end })
        })
        .collect();
    if all.is_empty() {
        return ItemHit::NoMatchAtAll;
    }
    if forward {
        if let Some(&item_match) = all.iter().find(|m| (m.item, m.start) > from) {
            return ItemHit::Found {
                item_match,
                wrapped: false,
            };
        }
        if wrapscan {
            return ItemHit::Found {
                item_match: all[0],
                wrapped: true,
            };
        }
    } else {
        if let Some(&item_match) = all.iter().rev().find(|m| (m.item, m.start) < from) {
            return ItemHit::Found {
                item_match,
                wrapped: false,
            };
        }
        if wrapscan {
            return ItemHit::Found {
                item_match: *all.last().expect("checked non-empty above"),
                wrapped: true,
            };
        }
    }
    ItemHit::NoMatchInDirection
}

/// The pattern `*`/`#` (`whole_word = true`) or `g*`/`g#` (`false`) would
/// build from `text` — one item's whole text, standing in for "the word
/// under the cursor" a buffer-based search has — literally escaped at
/// Vim's `magic` level and, for the word-bounded form, wrapped in `\<`…
/// `\>`. Pass the result to [`ItemMatcher::new`] with `smartcase_applies =
/// false`, matching `:h 'smartcase'`'s rule that `*`/`#` never consult it.
pub fn pattern_for_item_text(text: &str, whole_word: bool) -> String {
    let escaped = vim_regex::escape_vim_literal(text, true);
    if whole_word {
        format!("\\<{escaped}\\>")
    } else {
        escaped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matcher(pattern: &str) -> ItemMatcher {
        ItemMatcher::new(pattern, false, false, true).expect("valid pattern")
    }

    #[test]
    fn item_matches_reports_every_match_in_one_item() {
        let m = matcher("a");
        assert_eq!(m.item_matches("banana"), vec![(1, 2), (3, 4), (5, 6)]);
    }

    #[test]
    fn find_item_match_moves_forward_across_items() {
        let items = ["foo", "bar", "foo"];
        let m = matcher("foo");
        let hit = find_item_match(&items, &m, (0, 0), true, true);
        assert_eq!(
            hit,
            ItemHit::Found {
                item_match: ItemMatch {
                    item: 2,
                    start: 0,
                    end: 3
                },
                wrapped: false,
            }
        );
    }

    #[test]
    fn find_item_match_wraps_forward_to_the_start_of_the_sequence() {
        let items = ["foo", "bar", "foo"];
        let m = matcher("foo");
        // Starting past item 2's match, the only way forward is to wrap.
        let hit = find_item_match(&items, &m, (2, 0), true, true);
        assert_eq!(
            hit,
            ItemHit::Found {
                item_match: ItemMatch {
                    item: 0,
                    start: 0,
                    end: 3
                },
                wrapped: true,
            }
        );
    }

    #[test]
    fn find_item_match_without_wrapscan_reports_no_match_in_direction() {
        let items = ["foo", "bar", "foo"];
        let m = matcher("foo");
        let hit = find_item_match(&items, &m, (2, 0), true, false);
        assert_eq!(hit, ItemHit::NoMatchInDirection);
    }

    #[test]
    fn find_item_match_searches_backward_and_wraps() {
        let items = ["foo", "bar", "foo"];
        let m = matcher("foo");
        let hit = find_item_match(&items, &m, (0, 0), false, true);
        assert_eq!(
            hit,
            ItemHit::Found {
                item_match: ItemMatch {
                    item: 2,
                    start: 0,
                    end: 3
                },
                wrapped: true,
            }
        );
    }

    #[test]
    fn find_item_match_skips_the_match_the_cursor_is_already_on() {
        let items = ["abab"];
        let m = matcher("a");
        let hit = find_item_match(&items, &m, (0, 0), true, true);
        assert_eq!(
            hit,
            ItemHit::Found {
                item_match: ItemMatch {
                    item: 0,
                    start: 2,
                    end: 3
                },
                wrapped: false,
            }
        );
    }

    #[test]
    fn find_item_match_reports_no_match_at_all() {
        let items = ["foo", "bar"];
        let m = matcher("zzz");
        assert_eq!(
            find_item_match(&items, &m, (0, 0), true, true),
            ItemHit::NoMatchAtAll
        );
    }

    #[test]
    fn case_override_ignore_matches_regardless_of_case() {
        let m = matcher("\\cFOO");
        assert!(m.is_match("foo"));
    }

    #[test]
    fn case_override_match_stays_case_sensitive() {
        let m = matcher("\\Cfoo");
        assert!(!m.is_match("FOO"));
        assert!(m.is_match("foo"));
    }

    #[test]
    fn smartcase_applies_when_requested() {
        let m = ItemMatcher::new("Foo", true, true, true).expect("valid pattern");
        assert!(
            !m.is_match("foo"),
            "uppercase in pattern forces case-sensitive under smartcase"
        );
        let m = ItemMatcher::new("foo", true, true, true).expect("valid pattern");
        assert!(
            m.is_match("FOO"),
            "lowercase pattern stays insensitive under smartcase"
        );
    }

    #[test]
    fn pattern_for_item_text_is_word_bounded_for_star() {
        assert_eq!(pattern_for_item_text("foo.bar", true), "\\<foo\\.bar\\>");
        assert_eq!(pattern_for_item_text("foo.bar", false), "foo\\.bar");
    }

    #[test]
    fn star_pattern_never_consults_smartcase() {
        // `*`'s own rule (`:h 'smartcase'`): pass smartcase_applies = false
        // even though the host's own 'smartcase' option is on and the
        // pattern has an uppercase letter — with 'ignorecase' on, the
        // search stays insensitive regardless, exactly like real Vim's
        // `*` does.
        let pattern = pattern_for_item_text("Total", true);
        let star = ItemMatcher::new(&pattern, true, true, false).expect("valid pattern");
        assert!(star.is_match("Total"));
        assert!(
            star.is_match("total"),
            "star never consults smartcase, so it stays insensitive"
        );
        // Contrast: a typed `/Total` search (smartcase_applies = true) does
        // respect smartcase and goes case-sensitive because of the
        // uppercase letter.
        let typed = ItemMatcher::new(&pattern, true, true, true).expect("valid pattern");
        assert!(!typed.is_match("total"));
    }
}
