//! Cell-grid layout for [`Toolbar`] — the measure/pack half of this
//! widget's TUI story, written in whole terminal cells.
//!
//! Every entry point here funnels into
//! [`Toolbar::layout_with_options`]/[`Toolbar::layout_with_overflow`]
//! with [`super::cell_item_width`] as the measurer, so a terminal and a
//! pixel backend share one packing algorithm and differ only in the unit
//! they measure in. [`super::cell_paint`] paints what these resolve, and
//! [`crate::primitive::Primitive::layout`]'s own
//! [`crate::primitive::Units::Cells`] branch resolves through
//! [`tui_toolbar_layout_with_options`] — so paint, hit-test and the
//! widget contract can never disagree about where an item sits.
//!
//! `#[cfg(feature = "tui")]`: the geometry is expressed in
//! [`ratatui::layout::Rect`]'s whole-cell `u16`s, the same unit
//! [`super::cell_paint`] writes glyphs in.

use ratatui::layout::Rect;

#[cfg(test)]
use super::{choose_group_tiers, GroupDegradeTier};
use super::{
    Toolbar, ToolbarButton, ToolbarItemKind, ToolbarItemMeasure, ToolbarLayout,
    ToolbarLayoutOptions, ToolbarOrientation, ToolbarOverflow, ToolbarOverflowPriorities,
    ToolbarVAlign,
};

/// Resolve which row within `[area.y, area.y + area.height)` button /
/// label text paints on, per `valign`. TUI's own cell-grid
/// twin of [`super::valign_offset_y`] — kept
/// separate because a terminal row is already a quantized unit, so
/// folding this into the pixel-unit `f32` formula would just re-round
/// it back.
///
/// `Center`'s formula places text on the row above centre for even
/// heights, matching the pixel backends' `(slot_height - content_height) / 2.0`
/// integer-truncating behaviour.
pub(crate) fn tui_text_row(valign: ToolbarVAlign, area: Rect) -> u16 {
    match valign {
        ToolbarVAlign::Top => area.y,
        ToolbarVAlign::Center => area.y + area.height.saturating_sub(1) / 2,
        ToolbarVAlign::Bottom => area.y + area.height.saturating_sub(1),
    }
}

/// The cell-unit width of a single toolbar item, shared with every
/// other cell-grid caller — see [`super::cell_item_width`].
pub(crate) use super::cell_item_width as tui_item_width;

/// `bar` as it actually paints inside `width` cells — the terminal's own
/// call into the shared, unit-agnostic [`super::toolbar_effective`]
/// degrade ladder (see that function's own doc), fed [`tui_item_width`]
/// as its measurer so every width it compares is in whole cells.
fn tui_toolbar_effective(bar: &Toolbar, width: f32) -> Toolbar {
    super::toolbar_effective(bar, width, tui_item_width)
}

/// Which row within `rows` [`super::cell_paint::draw_group_horizontal`]
/// paints a [`ToolbarButton::Group`]'s `caption` text on, given the row
/// the group's own content starts on (`text_row`) and how many rows that
/// content spans (`content_rows` — [`super::group_content_rows`]).
///
/// A plain group's content is one row (`text_row`), so the caption goes
/// directly under it when `rows` has a second row to spare, otherwise
/// directly over it, otherwise `None` (a single-row slot has no second
/// row to spare — the caption silently doesn't paint, the same graceful
/// degrade every other TUI chrome in this module falls back to under
/// width pressure). Taller content — a
/// [`crate::primitives::button::ButtonSize::Large`] child's icon over
/// label, a [`ToolbarButton::Stack`]'s rows — puts the caption
/// `content_rows` rows under `text_row` when there's room, otherwise one
/// row over it (never between content rows), otherwise `None`.
///
/// The single source of truth for "which row is the caption's" — both
/// the paint path (which row to paint `caption` on, and which rows to
/// exclude it from) and [`tui_toolbar_effective_layout`] (which row to
/// carve out of a captioned `Group`'s own hit-test bounds) resolve it
/// here, so they can never disagree about where the caption lands.
pub(super) fn group_caption_row(
    text_row: u16,
    rows: &std::ops::Range<u16>,
    content_rows: u16,
) -> Option<u16> {
    let below = text_row + content_rows.max(1);
    if below < rows.end {
        Some(below)
    } else if text_row > rows.start {
        Some(text_row - 1)
    } else {
        None
    }
}

/// Shrink a captioned [`ToolbarButton::Group`]'s own bounds, and every one
/// of its children's bounds, down to the side of the caption row that
/// holds `text_row` — the caption is a row of its own, not a surface a
/// child's click/hover region also claims. On a bar taller than the 2
/// rows [`Toolbar::measure`] recommends for a captioned bar (extra rows
/// a caller reserved for its own reasons — e.g. a multi-`valign` demo),
/// this also drops whichever padding rows sit on the *other* side of the
/// caption from `text_row`: a `Rect` can express only one contiguous
/// span, so the span kept is the one the content row itself is in.
///
/// `valign` and `area` resolve the same `text_row`
/// [`super::cell_paint::draw_toolbar_with_options`] paints content on, so
/// the row this carves out of the hit-test geometry is the exact row
/// [`super::cell_paint::draw_group_horizontal`]'s own `content_rows`
/// carves out of the painted fill — paint and hit-test can't drift apart
/// on which row is excluded.
fn exclude_group_caption_rows(
    layout: &mut ToolbarLayout,
    bar: &Toolbar,
    area: Rect,
    valign: ToolbarVAlign,
) {
    if area.height < 2 {
        // No spare row to carve a caption into — nothing to exclude.
        return;
    }
    let text_row = tui_text_row(valign, area);
    let rows = area.y..area.y + area.height;

    for vis in &mut layout.visible_items {
        if vis.kind != ToolbarItemKind::Group {
            continue;
        }
        let Some(ToolbarButton::Group {
            caption: Some(_),
            items,
            ..
        }) = bar.buttons.get(vis.item_idx)
        else {
            continue;
        };
        let content_rows = super::group_content_rows(items) as u16;
        let Some(caption_row) = group_caption_row(text_row, &rows, content_rows) else {
            continue;
        };
        trim_caption_row(&mut vis.bounds, text_row, caption_row);
        for child in &mut vis.group_children {
            trim_caption_row(&mut child.bounds, text_row, caption_row);
        }
        // Stacked buttons re-tile the carved span row by row rather than
        // keeping whatever a per-row trim left of their original rows.
        super::restack_group_children(
            &mut vis.group_children,
            items,
            vis.bounds.y,
            vis.bounds.height,
        );
    }
}

/// Shrink `bounds` down to whichever side of `caption_row` holds
/// `text_row` — the per-`Rect` half of [`exclude_group_caption_rows`].
/// A no-op when `caption_row` doesn't actually fall inside `bounds`.
fn trim_caption_row(bounds: &mut crate::event::Rect, text_row: u16, caption_row: u16) {
    let top = bounds.y.round() as u16;
    let height = bounds.height.round() as u16;
    if height == 0 {
        return;
    }
    let bottom = top + height; // exclusive
    if caption_row < top || caption_row >= bottom {
        return;
    }
    if caption_row > text_row {
        // Keep [top, caption_row).
        bounds.height = (caption_row - top) as f32;
    } else {
        // Keep [caption_row + 1, bottom).
        bounds.y = (caption_row + 1) as f32;
        bounds.height = (bottom - (caption_row + 1)) as f32;
    }
}

/// [`tui_toolbar_effective`] plus the layout it produces, computed once so
/// every caller indexes the same (possibly degraded) button list the
/// layout's `item_idx`s refer to.
///
/// `valign` is only used to find (and exclude from every captioned
/// `Group`'s own hit-test bounds) the row its caption paints on — see
/// [`exclude_group_caption_rows`]. A caller with no real `valign` of its
/// own (every call site but [`super::cell_paint::draw_toolbar_with_options`])
/// passes [`ToolbarVAlign::default`], matching the `Top` alignment this
/// layout already assumed before captions existed.
///
/// Takes `options` from the caller rather than re-deriving it from
/// `bar.item_gap` — a caller with its own [`ToolbarLayoutOptions`] (e.g.
/// [`tui_toolbar_layout_with_options`]) must have every option it set
/// (`item_gap`, `pin_trailing_overflow_to_origin`, …) actually reach the
/// cell grid; a caller with no options of its own (e.g. [`tui_toolbar_layout`])
/// passes [`Toolbar::layout_options`] so the descriptor's own value still
/// applies.
pub(super) fn tui_toolbar_effective_layout(
    bar: &Toolbar,
    area: Rect,
    options: ToolbarLayoutOptions,
    valign: ToolbarVAlign,
) -> (Toolbar, ToolbarLayout) {
    let effective = tui_toolbar_effective(bar, area.width as f32);
    let mut layout = effective.layout_with_options(
        area.x as f32,
        area.y as f32,
        area.width as f32,
        area.height.max(1) as f32,
        options,
        |btn| ToolbarItemMeasure::new(tui_item_width(btn)),
    );
    exclude_group_caption_rows(&mut layout, &effective, area, valign);
    (effective, layout)
}

/// Compute the layout the rasteriser would produce. No paint side-effects.
///
/// When `bar` has a [`ToolbarButton::Group`] too wide for `area.width`,
/// this is the layout of the *degraded* bar — see [`tui_toolbar_effective`]
/// — so a caller using this purely for hit-testing (e.g. the backend's
/// click router) agrees with whatever [`draw_toolbar_with_options`] last
/// painted at the same `area`.
pub fn tui_toolbar_layout(bar: &Toolbar, area: Rect) -> ToolbarLayout {
    tui_toolbar_effective_layout(bar, area, bar.layout_options(), ToolbarVAlign::default()).1
}

/// [`tui_toolbar_layout_with_options`], plus the effective (possibly
/// group-degraded) bar the returned layout's `item_idx`s address — see
/// [`tui_toolbar_effective_layout`]. A [`ToolbarOrientation::Vertical`]
/// bar never degrades (no [`GroupDegradeTier`] applies to a rail), so its
/// own `effective` is `bar` unchanged.
pub(super) fn tui_toolbar_effective_layout_with_options(
    bar: &Toolbar,
    area: Rect,
    options: ToolbarLayoutOptions,
    valign: ToolbarVAlign,
) -> (Toolbar, ToolbarLayout) {
    match options.orientation {
        ToolbarOrientation::Horizontal => tui_toolbar_effective_layout(bar, area, options, valign),
        ToolbarOrientation::Vertical => (
            bar.clone(),
            bar.layout_with_options(
                area.x as f32,
                area.y as f32,
                area.width.max(1) as f32,
                area.height as f32,
                options,
                |_btn| ToolbarItemMeasure::new(1.0),
            ),
        ),
    }
}

/// [`tui_toolbar_layout`], plus [`ToolbarLayoutOptions`]: a
/// [`ToolbarOrientation::Vertical`] bar measures every item at a fixed
/// 1-row height — the "one item per row" degrade this rasteriser uses for
/// a vertical strip, since a terminal cell has no sub-row granularity to
/// spend on a taller/shorter item the way a pixel backend could.
pub fn tui_toolbar_layout_with_options(
    bar: &Toolbar,
    area: Rect,
    options: ToolbarLayoutOptions,
) -> ToolbarLayout {
    tui_toolbar_effective_layout_with_options(bar, area, options, ToolbarVAlign::default()).1
}

/// [`ToolbarLayoutOptions`] for the vertical icon-rail shape
/// [`crate::primitives::activity_bar::ActivityBar::to_toolbar_parts`]
/// produces: one item per row,
/// [`ToolbarLayoutOptions::with_pin_trailing_overflow_to_origin`] set —
/// the same collision rule [`crate::primitives::activity_bar::ActivityBar::layout`]
/// itself uses for its bottom-pinned group. Shared by
/// [`draw_toolbar_with_rail_style`] (painting, at the real `area` origin)
/// and `ActivityBar`'s own TUI rasteriser (hit regions, at origin
/// `(0.0, 0.0)`) so both agree on exactly the same geometry.
pub(crate) fn rail_layout_options() -> ToolbarLayoutOptions {
    ToolbarLayoutOptions::new()
        .with_orientation(ToolbarOrientation::Vertical)
        .with_pin_trailing_overflow_to_origin(true)
}

/// Compute the layout [`draw_toolbar_with_overflow`] would paint. No
/// paint side-effects — same split [`tui_toolbar_layout`] keeps from
/// [`draw_toolbar`], so a click router can hit-test without a `Buffer`.
///
/// [`ToolbarOverflow::Wrap`] always measures each wrapped line at exactly
/// one terminal row — a terminal cell has no sub-row granularity to spend
/// on a taller line the way a pixel backend could — regardless of
/// `area.height`; [`ToolbarLayout::cross_extent`] on the result reports
/// how many rows the wrapped content actually used, so a caller sizes
/// `area` from that before the next [`draw_toolbar_with_overflow`] call.
/// [`ToolbarOverflow::Clip`]/[`ToolbarOverflow::Menu`] keep `area.height`
/// as the single line's row count, same as [`tui_toolbar_layout`].
///
/// A host that skips the resize step above still gets every wrapped line
/// back in `visible_items` (so a 1-row probe `area` can still discover
/// `cross_extent`), but any item on a row at or past `area.height` is
/// marked un-clickable, matching [`draw_toolbar_with_overflow`]'s own clip
/// at `area_bottom` — otherwise [`ToolbarLayout::hit_test`] would report a
/// hit on a button never actually painted.
pub fn tui_toolbar_layout_with_overflow(
    bar: &Toolbar,
    area: Rect,
    options: ToolbarLayoutOptions,
    priorities: &ToolbarOverflowPriorities,
) -> ToolbarLayout {
    tui_toolbar_effective_layout_with_overflow(
        bar,
        area,
        options,
        priorities,
        ToolbarVAlign::default(),
    )
    .1
}

/// [`tui_toolbar_layout_with_overflow`], plus the effective (possibly
/// group-degraded) bar the returned layout's `item_idx`s address — see
/// [`tui_toolbar_effective_layout`]. Only the `Clip` branch ever degrades
/// (it defers to [`tui_toolbar_effective_layout_with_options`]); `Wrap`,
/// `Menu` and a vertical rail have no [`GroupDegradeTier`] of their own,
/// so their own `effective` is `bar` unchanged.
///
/// `valign` reaches only the `Clip` branch — the one whose `area.height`
/// can be a multi-row captioned `Group`'s own slot (see
/// [`tui_toolbar_effective_layout`]'s own doc). `Wrap` always measures a
/// one-row line and `Menu` has no caption-exclusion logic of its own yet,
/// so `valign` is a no-op for both.
pub(super) fn tui_toolbar_effective_layout_with_overflow(
    bar: &Toolbar,
    area: Rect,
    options: ToolbarLayoutOptions,
    priorities: &ToolbarOverflowPriorities,
    valign: ToolbarVAlign,
) -> (Toolbar, ToolbarLayout) {
    // `Clip` matches [`tui_toolbar_layout_with_options`] exactly, group
    // degrade tiers included — compute it that way instead of re-deriving.
    if options.overflow == ToolbarOverflow::Clip {
        return tui_toolbar_effective_layout_with_options(bar, area, options, valign);
    }

    let line_height: f32 = match options.overflow {
        ToolbarOverflow::Wrap => 1.0,
        _ => area.height.max(1) as f32,
    };
    let mut layout = match options.orientation {
        ToolbarOrientation::Horizontal => bar.layout_with_overflow(
            area.x as f32,
            area.y as f32,
            area.width as f32,
            line_height,
            options,
            priorities,
            |btn| ToolbarItemMeasure::new(tui_item_width(btn)),
        ),
        ToolbarOrientation::Vertical => bar.layout_with_overflow(
            area.x as f32,
            area.y as f32,
            area.width.max(1) as f32,
            area.height as f32,
            options,
            priorities,
            |_btn| ToolbarItemMeasure::new(1.0),
        ),
    };

    layout.demote_lines_past(options, area.y as f32 + area.height as f32);

    (bar.clone(), layout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::WidgetId;

    fn mk_action(id: &str, label: &str) -> ToolbarButton {
        ToolbarButton::Action {
            id: WidgetId::new(id),
            label: label.to_string(),
            icon: None,
            key_hint: None,
            enabled: true,
            is_active: false,
            tooltip: String::new(),
            spec: None,
        }
    }

    fn mk_action_with_icon(id: &str, label: &str, icon: &str) -> ToolbarButton {
        ToolbarButton::Action {
            id: WidgetId::new(id),
            label: label.to_string(),
            icon: Some(icon.to_string()),
            key_hint: None,
            enabled: true,
            is_active: false,
            tooltip: String::new(),
            spec: None,
        }
    }

    fn mk_group(id: &str, items: Vec<ToolbarButton>) -> ToolbarButton {
        ToolbarButton::Group {
            id: WidgetId::new(id),
            exclusive: false,
            label: None,
            caption: None,
            items,
        }
    }

    /// A nav-style group: 2 icon+label children, 26 cells at
    /// [`GroupDegradeTier::Full`], 13 at [`GroupDegradeTier::IconOnly`] —
    /// the same shape and numbers [`super::super::cell_paint::tests::narrow_group_degrades_icon_only_then_flat`]
    /// exercises for a single group.
    fn mk_nav_group(id: &str) -> ToolbarButton {
        mk_group(
            id,
            vec![
                mk_action_with_icon("back", "Back", "◀"),
                mk_action_with_icon("forward", "Forward", "▶"),
            ],
        )
    }

    /// 3 nav-style groups, each 26 cells at `Full`/13 at `IconOnly`, fit
    /// at `width = 70`: `Full` alone needs `78` (too wide), but stepping
    /// only the rightmost group to `IconOnly` (`26 + 26 + 13 = 65`)
    /// already fits — so the other two groups must stay at `Full`, not
    /// drop together with it.
    #[test]
    fn exactly_one_group_degrades_the_other_two_stay_full() {
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_nav_group("g1"), mk_nav_group("g2"), mk_nav_group("g3")],
            ..Default::default()
        };
        let tiers = choose_group_tiers(&bar, 70.0, tui_item_width);
        assert_eq!(
            tiers,
            vec![
                GroupDegradeTier::Full,
                GroupDegradeTier::Full,
                GroupDegradeTier::IconOnly,
            ],
            "only the rightmost group should have degraded: {tiers:?}"
        );

        let effective = tui_toolbar_effective(&bar, 70.0);
        let ToolbarButton::Group {
            items: g1_items, ..
        } = &effective.buttons[0]
        else {
            panic!("expected a group at index 0");
        };
        let ToolbarButton::Group {
            items: g3_items, ..
        } = &effective.buttons[2]
        else {
            panic!("expected a group at index 2");
        };
        assert!(
            matches!(&g1_items[0], ToolbarButton::Action { label, .. } if label == "Back"),
            "the untouched group keeps its child labels: {g1_items:?}"
        );
        assert!(
            matches!(&g3_items[0], ToolbarButton::Action { label, .. } if label.is_empty()),
            "the degraded group drops its child labels: {g3_items:?}"
        );
    }

    /// With 3 nav-style groups (`Full = 26`, `IconOnly = 13`, `Flat = 23`
    /// each), a width where two groups must shrink needs every group's
    /// `IconOnly` step tried, right-to-left, before any group's `Flat`
    /// step: `Flat` is *wider* than `IconOnly` for a group whose children
    /// have icons, so stepping the rightmost group straight to `Flat`
    /// before trying `IconOnly` on the next one would make the bar wider,
    /// not narrower, and leave it unable to fit without flattening every
    /// group. [`choose_group_tiers`] must instead step every group to
    /// `IconOnly` first (`26 + 13 + 13 = 52`, which fits at `width = 55`)
    /// and never reach `Flat` here at all.
    #[test]
    fn two_groups_degrading_never_passes_through_flat_first() {
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_nav_group("g1"), mk_nav_group("g2"), mk_nav_group("g3")],
            ..Default::default()
        };
        let tiers = choose_group_tiers(&bar, 55.0, tui_item_width);
        assert_eq!(
            tiers,
            vec![
                GroupDegradeTier::Full,
                GroupDegradeTier::IconOnly,
                GroupDegradeTier::IconOnly,
            ],
            "g1 should stay Full, g2 and g3 should stop at IconOnly — \
             never all three at Flat: {tiers:?}"
        );
        assert!(
            !tiers.contains(&GroupDegradeTier::Flat),
            "no group should ever reach Flat at this width: {tiers:?}"
        );
    }

    /// Every group already fits — [`choose_group_tiers`] leaves every
    /// entry at `Full`, and [`tui_toolbar_effective`] returns a value
    /// equal to `bar` (short-circuiting before cloning and remapping it).
    #[test]
    fn every_group_fitting_stays_full() {
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![mk_nav_group("g1"), mk_nav_group("g2")],
            ..Default::default()
        };
        let tiers = choose_group_tiers(&bar, 200.0, tui_item_width);
        assert_eq!(tiers, vec![GroupDegradeTier::Full, GroupDegradeTier::Full]);
        assert_eq!(tui_toolbar_effective(&bar, 200.0), bar);
    }

    /// Mixed tiers remap [`Toolbar::focused_index`]/[`Toolbar::hovered_index`]
    /// and the `(item, child)` pairs correctly: a group with no icon on
    /// its children can't shrink at [`GroupDegradeTier::IconOnly`] (that
    /// tier is a no-op for it), so it's forced all the way to `Flat` to
    /// fit — while an earlier group that already fits on its own stays
    /// `Full`, and a trailing plain `Action`'s index shifts by however
    /// many extra slots the flattened group's children added.
    #[test]
    fn mixed_tiers_remap_indices_and_group_child_pairs() {
        let g1 = mk_group("g1", vec![mk_action("x", "X")]);
        let g2 = mk_group("g2", vec![mk_action("c1", "C1"), mk_action("c2", "C2")]);
        let bar = Toolbar {
            id: WidgetId::new("tb"),
            buttons: vec![g1, g2, mk_action("d", "D")],
            hovered_index: Some(2),
            focused_group_child: Some((0, 0)),
            hovered_group_child: Some((1, 1)),
            ..Default::default()
        };

        // Full (27) doesn't fit; `g2`'s children have no icon so
        // `IconOnly` can't shrink it either (still 27) — only `Flat`
        // (24) does.
        let tiers = choose_group_tiers(&bar, 25.0, tui_item_width);
        assert_eq!(
            tiers,
            vec![
                GroupDegradeTier::Full,
                GroupDegradeTier::Flat,
                GroupDegradeTier::Full,
            ],
            "g1 untouched, g2 forced to Flat, nothing to do for a non-group slot: {tiers:?}"
        );

        let effective = tui_toolbar_effective(&bar, 25.0);
        // g1 (1 item) + g2's 2 spliced children + the trailing D = 4.
        assert_eq!(effective.buttons.len(), 4);
        assert!(matches!(&effective.buttons[0], ToolbarButton::Group { .. }));
        assert!(matches!(
            &effective.buttons[3],
            ToolbarButton::Action { label, .. } if label == "D"
        ));
        assert_eq!(
            effective.hovered_index,
            Some(3),
            "D shifts from slot 2 to slot 3 once g2's single slot becomes 2"
        );
        assert_eq!(
            effective.focused_group_child,
            Some((0, 0)),
            "g1's own pair is untouched — nothing before it moved"
        );
        assert_eq!(
            effective.hovered_group_child, None,
            "g2's own pair is cleared — it has no slot once flattened"
        );
    }
}
