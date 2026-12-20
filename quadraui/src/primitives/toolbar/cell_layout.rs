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

/// How a horizontal [`ToolbarButton::Group`] degrades when the bar is too
/// narrow to paint it at full size — tried in this order by
/// [`choose_group_tier`]:
///
/// 1. [`Self::Full`]: every child keeps its icon, label and key hint.
/// 2. [`Self::IconOnly`]: child labels/key-hints drop, icons stay — same
///    `[ icon ]` compaction a standalone icon-only `Action` already gets
///    from [`tui_item_width`].
/// 3. [`Self::Flat`]: the group itself disappears — its children splice
///    into the bar as ordinary top-level items, each painting its own
///    `[ … ]` bracket, with no shared border or divider at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GroupDegradeTier {
    Full,
    IconOnly,
    Flat,
}

/// [`GroupDegradeTier::IconOnly`]'s per-child transform: clear `label`/
/// `key_hint` on an [`ToolbarButton::Action`] that has an icon to fall
/// back to (an icon-less child can't shrink further, so it's left
/// untouched and stays at [`GroupDegradeTier::Full`] size even inside an
/// `IconOnly` group).
fn tui_group_child_icon_only(btn: &ToolbarButton) -> ToolbarButton {
    match btn {
        ToolbarButton::Action {
            id,
            icon: Some(icon),
            enabled,
            is_active,
            tooltip,
            spec,
            ..
        } => ToolbarButton::Action {
            id: *id,
            label: String::new(),
            icon: Some(icon.clone()),
            key_hint: None,
            enabled: *enabled,
            is_active: *is_active,
            tooltip: tooltip.clone(),
            spec: spec.clone(),
        },
        other => other.clone(),
    }
}

/// Build `bar.buttons` as it paints at `tier`, plus a map from each
/// original top-level index to its new index (`None` when that index no
/// longer names a single item — only possible for a flattened `Group`,
/// which has no slot of its own once its children splice into the bar).
fn tui_tiered_buttons(
    buttons: &[ToolbarButton],
    tier: GroupDegradeTier,
) -> (Vec<ToolbarButton>, Vec<Option<usize>>) {
    match tier {
        GroupDegradeTier::Full => (buttons.to_vec(), (0..buttons.len()).map(Some).collect()),
        GroupDegradeTier::IconOnly => {
            let out = buttons
                .iter()
                .map(|b| match b {
                    ToolbarButton::Group {
                        id,
                        items,
                        exclusive,
                        label,
                        caption,
                    } => ToolbarButton::Group {
                        id: *id,
                        items: items.iter().map(tui_group_child_icon_only).collect(),
                        exclusive: *exclusive,
                        label: label.clone(),
                        caption: caption.clone(),
                    },
                    other => other.clone(),
                })
                .collect();
            (out, (0..buttons.len()).map(Some).collect())
        }
        GroupDegradeTier::Flat => {
            let mut out = Vec::with_capacity(buttons.len());
            let mut map = Vec::with_capacity(buttons.len());
            for b in buttons {
                match b {
                    ToolbarButton::Group { items, .. } => {
                        map.push(None);
                        out.extend(items.iter().cloned());
                    }
                    other => {
                        map.push(Some(out.len()));
                        out.push(other.clone());
                    }
                }
            }
            (out, map)
        }
    }
}

/// Pick the narrowest-fitting [`GroupDegradeTier`] for `bar` inside
/// `width` cells — [`GroupDegradeTier::Full`] when it already fits,
/// otherwise [`GroupDegradeTier::IconOnly`], otherwise
/// [`GroupDegradeTier::Flat`]. A bar with no [`ToolbarButton::Group`]
/// is always [`GroupDegradeTier::Full`] (nothing to degrade).
fn choose_group_tier(bar: &Toolbar, width: f32) -> GroupDegradeTier {
    let total_width =
        |buttons: &[ToolbarButton]| -> f32 { buttons.iter().map(tui_item_width).sum() };
    if total_width(&bar.buttons) <= width {
        return GroupDegradeTier::Full;
    }
    let (icon_only, _) = tui_tiered_buttons(&bar.buttons, GroupDegradeTier::IconOnly);
    if total_width(&icon_only) <= width {
        return GroupDegradeTier::IconOnly;
    }
    GroupDegradeTier::Flat
}

/// `bar` as it actually paints inside `width` cells: unchanged when
/// everything fits, otherwise degraded per [`choose_group_tier`], with
/// [`Toolbar::focused_index`] and [`Toolbar::hovered_index`] both
/// remapped to match (or cleared, for a flattened `Group`'s own
/// now-nonexistent slot).
///
/// [`Toolbar::focused_group_child`] and [`Toolbar::hovered_group_child`]
/// need no remapping at [`GroupDegradeTier::Full`] or `IconOnly` — a
/// `Group`'s own top-level index and its children's order are both
/// unchanged by either tier, only a child's label/icon content shrinks.
/// At [`GroupDegradeTier::Flat`] every `Group` splices its children into
/// the bar as ordinary top-level items, so the `(item, child)` pair names
/// a nonexistent slot; both are cleared, same as a flattened `Group`'s own
/// `focused_index`/`hovered_index` slot above.
fn tui_toolbar_effective(bar: &Toolbar, width: f32) -> Toolbar {
    if !bar
        .buttons
        .iter()
        .any(|b| matches!(b, ToolbarButton::Group { .. }))
    {
        return bar.clone();
    }
    let tier = choose_group_tier(bar, width);
    if tier == GroupDegradeTier::Full {
        return bar.clone();
    }
    let (buttons, index_map) = tui_tiered_buttons(&bar.buttons, tier);
    let remap = |i: Option<usize>| i.and_then(|i| index_map.get(i).copied().flatten());
    let mut effective = bar.clone();
    effective.buttons = buttons;
    effective.focused_index = remap(bar.focused_index);
    effective.hovered_index = remap(bar.hovered_index);
    if tier == GroupDegradeTier::Flat {
        effective.focused_group_child = None;
        effective.hovered_group_child = None;
    }
    effective
}

/// Which row within `rows` [`super::cell_paint::draw_group_horizontal`]
/// paints a [`ToolbarButton::Group`]'s `caption` text on, given the row
/// the group's own content already paints on (`text_row`) and whether
/// that group holds a [`crate::primitives::button::ButtonSize::Large`]
/// child (`has_large_child`).
///
/// A plain group's content is one row (`text_row`), so the caption goes
/// directly under it when `rows` has a second row to spare, otherwise
/// directly over it, otherwise `None` (a single-row slot has no second
/// row to spare — the caption silently doesn't paint, the same graceful
/// degrade every other TUI chrome in this module falls back to under
/// width pressure). A `Large` child's content is *two* rows
/// (`text_row`, `text_row + 1` — the stacked icon and label), so its
/// caption goes two rows under `text_row` when there's room, otherwise
/// one row over it (never between the stacked pair), otherwise `None`.
///
/// The single source of truth for "which row is the caption's" — both
/// the paint path (which row to paint `caption` on, and which rows to
/// exclude it from) and [`tui_toolbar_effective_layout`] (which row to
/// carve out of a captioned `Group`'s own hit-test bounds) resolve it
/// here, so they can never disagree about where the caption lands.
pub(super) fn group_caption_row(
    text_row: u16,
    rows: &std::ops::Range<u16>,
    has_large_child: bool,
) -> Option<u16> {
    if has_large_child {
        return if text_row + 2 < rows.end {
            Some(text_row + 2)
        } else if text_row > rows.start {
            Some(text_row - 1)
        } else {
            None
        };
    }
    if text_row + 1 < rows.end {
        Some(text_row + 1)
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
        let has_large_child = items
            .iter()
            .any(|item| matches!(item, ToolbarButton::Action { spec, .. } if super::is_large_action(spec)));
        let Some(caption_row) = group_caption_row(text_row, &rows, has_large_child) else {
            continue;
        };
        trim_caption_row(&mut vis.bounds, text_row, caption_row);
        for child in &mut vis.group_children {
            trim_caption_row(&mut child.bounds, text_row, caption_row);
        }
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
