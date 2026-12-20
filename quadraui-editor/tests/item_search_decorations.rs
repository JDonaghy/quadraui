//! End-to-end: `quadraui_vim::item_search` finds matches over a flat,
//! non-text sequence (standing in for a spreadsheet's cells), and each
//! match is pushed into this crate's existing `RangeLayer` — no new
//! decoration kind, no per-item API on the decoration side. "Item `i`,
//! bytes `start..end`" is just `Range::new(Pos::new(i, start), Pos::new(i,
//! end))`, the exact shape a line-based host already uses.

use quadraui_editor::Decorations;
use quadraui_text::{Pos, Range};
use quadraui_vim::item_search::{find_item_match, pattern_for_item_text, ItemHit, ItemMatcher};

/// A spreadsheet row's cell text, one string per column — the kind of
/// non-text-document item this module's search is meant to run over.
fn cells() -> Vec<&'static str> {
    vec!["Revenue", "100", "Cost", "40", "Revenue", "120"]
}

#[test]
fn next_match_wraps_across_a_flat_cell_sequence() {
    let items = cells();
    let matcher = ItemMatcher::new("Revenue", false, false, true).expect("valid pattern");

    let first = find_item_match(&items, &matcher, (0, 0), true, true);
    assert_eq!(
        first,
        ItemHit::Found {
            item_match: quadraui_vim::item_search::ItemMatch {
                item: 4,
                start: 0,
                end: 7,
            },
            wrapped: false,
        }
    );

    // From the last match, the next forward search has nowhere to go but
    // wrap back to item 0.
    let Some(next_from) = (match first {
        ItemHit::Found { item_match, .. } => Some((item_match.item, item_match.start)),
        _ => None,
    }) else {
        panic!("expected a match");
    };
    let wrapped = find_item_match(&items, &matcher, next_from, true, true);
    assert_eq!(
        wrapped,
        ItemHit::Found {
            item_match: quadraui_vim::item_search::ItemMatch {
                item: 0,
                start: 0,
                end: 7,
            },
            wrapped: true,
        }
    );
}

#[test]
fn star_builds_a_whole_cell_pattern_and_highlights_land_in_the_existing_decoration_layer() {
    let items = cells();
    // `*` on cell 0 ("Revenue") — word-bounded, literal, never consults
    // smartcase.
    let pattern = pattern_for_item_text(items[0], true);
    let matcher = ItemMatcher::new(&pattern, false, true, false).expect("valid pattern");

    let mut decorations = Decorations::new();
    let mut ids = Vec::new();
    for (item_idx, text) in items.iter().enumerate() {
        for (start, end) in matcher.item_matches(text) {
            let range = Range::new(Pos::new(item_idx, start), Pos::new(item_idx, end));
            ids.push(decorations.search_matches.insert(range, ()));
        }
    }

    assert_eq!(decorations.search_matches.len(), 2);
    let hit_items: Vec<usize> = decorations
        .search_matches
        .iter()
        .map(|(_, range, _)| range.start.line)
        .collect();
    assert!(hit_items.contains(&0));
    assert!(hit_items.contains(&4));

    // `RangeLayer::on_line` reads back per-item exactly like a per-line host
    // already does — "line" here is just "item index".
    let on_item_4: Vec<_> = decorations.search_matches.on_line(4).collect();
    assert_eq!(on_item_4.len(), 1);
    let (_, start_col, end_col, _) = on_item_4[0];
    assert_eq!(start_col, 0);
    assert_eq!(end_col, Some(7));

    assert!(decorations.search_matches.on_line(2).next().is_none());

    // Layer insertion returned a usable id per match.
    assert_eq!(ids.len(), 2);
}
