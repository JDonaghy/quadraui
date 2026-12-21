//! End-to-end: `quadraui_vim::item_search` finds matches over a flat,
//! non-text sequence (standing in for a spreadsheet's cells), and each
//! match is pushed into this crate's existing `RangeLayer` — no new
//! decoration kind, no per-item API on the decoration side. `ItemMatch`'s
//! `start`/`end` are byte offsets (`vim_regex`'s native unit); pushing those
//! straight into `Pos::new` would misplace a highlight on any item that
//! isn't pure ASCII, since `Pos::col` counts `char`s. `ItemMatch::
//! to_char_range` does that conversion, giving "item `i`, chars
//! `start..end`" as the exact `Range` shape a line-based host already uses.

use quadraui_editor::Decorations;
use quadraui_vim::item_search::{
    find_item_match, pattern_for_item_text, ItemHit, ItemMatch, ItemMatcher,
};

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
            item_match: ItemMatch {
                item: 4,
                start: 0,
                end: 7,
            },
            wrapped: false,
        }
    );

    // From the last match, the next forward search has nowhere to go but
    // wrap back to item 0.
    let ItemHit::Found { item_match, .. } = first else {
        panic!("expected a match");
    };
    let wrapped = find_item_match(
        &items,
        &matcher,
        (item_match.item, item_match.start),
        true,
        true,
    );
    assert_eq!(
        wrapped,
        ItemHit::Found {
            item_match: ItemMatch {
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
            let item_match = ItemMatch {
                item: item_idx,
                start,
                end,
            };
            let range = item_match.to_char_range(text);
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

#[test]
fn highlight_lands_on_char_columns_for_a_multibyte_cell() {
    // "Café" is 4 chars but 5 bytes ('é' is 2 bytes): a highlight built
    // straight from byte offsets would land one column too far right.
    let items = ["Total: Café", "Other"];
    let matcher = ItemMatcher::new("Café", false, false, true).expect("valid pattern");

    let mut decorations = Decorations::new();
    for (item_idx, text) in items.iter().enumerate() {
        for (start, end) in matcher.item_matches(text) {
            let item_match = ItemMatch {
                item: item_idx,
                start,
                end,
            };
            decorations
                .search_matches
                .insert(item_match.to_char_range(text), ());
        }
    }

    let on_item_0: Vec<_> = decorations.search_matches.on_line(0).collect();
    assert_eq!(on_item_0.len(), 1);
    let (_, start_col, end_col, _) = on_item_0[0];
    // "Total: " is 7 chars (and 7 bytes, all ASCII); "Café" starts at byte
    // 7 too, but ends at char 11 rather than byte 12.
    assert_eq!(start_col, 7);
    assert_eq!(end_col, Some(11));
}
