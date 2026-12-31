//! Layout for [`MultiSectionView`]: the chrome geometry (headers, aux
//! rows, bodies, scrollbars, dividers), the per-unit metrics and body
//! measurement it is resolved with, and the [`Primitive`] layout that adds
//! each visible body's own resolved layout on top.
//!
//! [`Primitive`]: crate::primitive::Primitive

use super::{
    AuxHit, Axis, DividerBounds, HeaderHit, MsvLayoutMetrics, MultiSectionView,
    MultiSectionViewHit, MultiSectionViewLayout, ScrollMode, ScrollbarHit, Section, SectionAux,
    SectionBody, SectionHeader, SectionLayout, SectionMeasure, SectionSize,
};
use crate::event::Rect;
use crate::layout::stack::{resolve_main_axis_sizes, MainAxisSpec};

impl MultiSectionView {
    /// Compute the full chrome layout for this view.
    ///
    /// `measure(section_idx) -> SectionMeasure` reports the body's
    /// natural content size (used by `SectionSize::Content` and
    /// `ContentClamped`) and the aux row size (used to subtract from
    /// the body area). The closure is called once per section.
    pub fn layout<F>(
        &self,
        bounds: Rect,
        metrics: MsvLayoutMetrics,
        measure: F,
    ) -> MultiSectionViewLayout
    where
        F: Fn(usize) -> SectionMeasure,
    {
        match self.axis {
            Axis::Vertical => self.layout_vertical(bounds, metrics, measure),
            Axis::Horizontal => {
                // Horizontal rasterisers not yet implemented; return an empty layout.
                MultiSectionViewLayout {
                    bounds,
                    axis: self.axis,
                    scroll_mode: self.scroll_mode,
                    sections: Vec::new(),
                    dividers: Vec::new(),
                    panel_scrollbar: None,
                    panel_scrollbar_thumb: None,
                    hit_regions: Vec::new(),
                }
            }
        }
    }

    fn layout_vertical<F>(
        &self,
        bounds: Rect,
        metrics: MsvLayoutMetrics,
        measure: F,
    ) -> MultiSectionViewLayout
    where
        F: Fn(usize) -> SectionMeasure,
    {
        let n = self.sections.len();
        if n == 0 {
            return MultiSectionViewLayout {
                bounds,
                axis: Axis::Vertical,
                scroll_mode: self.scroll_mode,
                sections: Vec::new(),
                dividers: Vec::new(),
                panel_scrollbar: None,
                panel_scrollbar_thumb: None,
                hit_regions: Vec::new(),
            };
        }

        // Pre-compute per-section measures in one pass; reused below.
        let measures: Vec<SectionMeasure> = (0..n).map(&measure).collect();

        // Container main-axis size after subtracting divider stripes
        // between non-collapsed sections. Dividers always sit between
        // sections (not above the first / below the last).
        let divider_count = if metrics.divider_size > 0.0 && n > 1 {
            (n - 1) as f32
        } else {
            0.0
        };
        let dividers_total = metrics.divider_size * divider_count;
        let usable_main = (bounds.height - dividers_total).max(0.0);

        // Per-section "must-have" main-axis cost: header + (aux if any).
        // This is paid even when collapsed for the header.
        let mut chrome_cost: Vec<f32> = vec![0.0; n];
        for i in 0..n {
            let aux = if self.sections[i].aux.is_some() {
                measures[i].aux_size
            } else {
                0.0
            };
            // Collapsed sections only show the header row.
            let chrome = if self.sections[i].collapsed {
                metrics.header_size
            } else {
                metrics.header_size + aux
            };
            chrome_cost[i] = chrome;
        }

        // ── Resolve per-section main-axis sizes ────────────────────
        let mut resolved = match self.scroll_mode {
            ScrollMode::WholePanel => {
                // Every section sized to chrome + content height.
                let mut sizes = Vec::with_capacity(n);
                for i in 0..n {
                    let body = if self.sections[i].collapsed {
                        0.0
                    } else {
                        measures[i].content_size
                    };
                    let total = chrome_cost[i] + body;
                    sizes.push(apply_min_max(&self.sections[i], total));
                }
                sizes
            }
            ScrollMode::PerSection => resolve_per_section_sizes(
                &self.sections,
                &measures,
                &chrome_cost,
                bounds.height,
                usable_main,
            ),
        };

        // Snap resolved sizes to integer cell multiples when the host
        // requests it (TUI). Without this, fractional section sizes
        // (e.g. 5.5 cells) cause paint to round to integer rows while
        // hit_test uses the raw fractional bounds — paint and click
        // disagree about which row is in which section. Distributes the
        // remainder one cell at a time so the sum still equals the
        // (integer) usable_main exactly.
        if metrics.cell_quantum > 0.0 && n > 0 {
            let q = metrics.cell_quantum;
            let target_total: f32 = resolved.iter().sum();
            let target_cells = (target_total / q).round() as i32;
            let mut snapped: Vec<i32> = resolved.iter().map(|s| (s / q).floor() as i32).collect();
            let mut remainder = target_cells - snapped.iter().sum::<i32>();
            // Order the indices by the size of the dropped fractional
            // part so the largest fractional shares get the spare
            // cells first — matches how layout managers usually break
            // ties on integer distribution.
            let mut order: Vec<(usize, f32)> = resolved
                .iter()
                .enumerate()
                .map(|(i, s)| (i, (s / q) - (s / q).floor()))
                .collect();
            order.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            let mut cursor = 0;
            while remainder > 0 && !order.is_empty() {
                let (idx, _) = order[cursor % order.len()];
                snapped[idx] += 1;
                remainder -= 1;
                cursor += 1;
            }
            // If we overshot (remainder negative), shave from the
            // smallest-fractional sections.
            if remainder < 0 {
                let mut order_rev = order;
                order_rev.reverse();
                let mut c = 0;
                while remainder < 0 && !order_rev.is_empty() {
                    let (idx, _) = order_rev[c % order_rev.len()];
                    if snapped[idx] > 1 {
                        snapped[idx] -= 1;
                        remainder += 1;
                    }
                    c += 1;
                }
            }
            resolved = snapped.into_iter().map(|s| (s as f32) * q).collect();
        }

        // ── Walk and emit per-section layouts + dividers ───────────
        let mut sections_out = Vec::with_capacity(n);
        let mut dividers = Vec::new();
        let mut hit_regions: Vec<(Rect, MultiSectionViewHit)> = Vec::new();

        let panel_sb_w = match self.scroll_mode {
            ScrollMode::WholePanel => {
                let total: f32 = resolved.iter().sum::<f32>() + dividers_total;
                if total > bounds.height {
                    metrics.scrollbar_size
                } else {
                    0.0
                }
            }
            ScrollMode::PerSection => 0.0,
        };

        // For WholePanel mode, sections stack at content size and the
        // viewport scrolls the whole panel. `panel_scroll` shifts every
        // section's y upward; the layout clamps the value internally to
        // `[0, total - viewport]` so sections never scroll past the
        // bottom even if the host stores an over-shot value (host's
        // stored scroll may exceed the clamp; layout only ever applies
        // the clamped value).
        let scroll_offset = match self.scroll_mode {
            ScrollMode::WholePanel => {
                let total: f32 = resolved.iter().sum::<f32>() + dividers_total;
                let max_scroll = (total - bounds.height).max(0.0);
                self.panel_scroll.clamp(0.0, max_scroll)
            }
            ScrollMode::PerSection => 0.0,
        };
        let mut y = bounds.y - scroll_offset;
        for i in 0..n {
            // For PerSection, each section is bounded by its resolved size.
            // For WholePanel, sections stack at content size and the panel
            // itself scrolls (content past bounds.height is clipped by the
            // backend; we still emit hit_regions / sections normally).
            let s_main = resolved[i];
            let s_top = y;

            let header_bounds = Rect::new(
                bounds.x,
                s_top,
                (bounds.width - panel_sb_w).max(0.0),
                metrics.header_size,
            );

            let mut content_top = s_top + metrics.header_size;

            let aux_bounds = if let Some(aux) = &self.sections[i].aux {
                if self.sections[i].collapsed {
                    None
                } else {
                    let aux_h = measures[i].aux_size;
                    let r = Rect::new(bounds.x, content_top, bounds.width, aux_h);
                    content_top += aux_h;
                    let _ = aux; // silences unused-binding warnings on cfg-narrow builds
                    Some(r)
                }
            } else {
                None
            };

            let collapsed = self.sections[i].collapsed;

            // Body and scrollbar split the remainder of this section's
            // main-axis budget.
            let remaining_main = (s_top + s_main - content_top).max(0.0);

            // Decide if a per-section scrollbar is reserved. PerSection
            // mode reserves one if body content overflows the body area;
            // WholePanel never reserves per-section scrollbars.
            let body_main = if collapsed { 0.0 } else { remaining_main };
            let needs_scrollbar = matches!(self.scroll_mode, ScrollMode::PerSection)
                && !collapsed
                && body_overflows(&self.sections[i], measures[i].content_size, body_main);
            let scrollbar_w = if needs_scrollbar {
                metrics.scrollbar_size
            } else {
                0.0
            };
            let body_w = (bounds.width - scrollbar_w - panel_sb_w).max(0.0);

            let body_bounds = Rect::new(bounds.x, content_top, body_w, body_main);
            let scrollbar_bounds = if needs_scrollbar {
                Some(Rect::new(
                    bounds.x + body_w,
                    content_top,
                    scrollbar_w,
                    body_main,
                ))
            } else {
                None
            };

            // Per-section thumb bounds — computed from the body's scroll state when
            // introspectable (Tree, List). For overflowing bodies without row-based
            // scroll the thumb bounds stay None; the hit-region emission below falls
            // back to a single combined-Thumb region covering the whole gutter.
            let thumb_bounds = match (scrollbar_bounds, body_scroll_state(&self.sections[i].body)) {
                (Some(sb), Some((scroll_rows, row_count))) if row_count > 0 => {
                    Some(compute_thumb_bounds(
                        sb,
                        scroll_rows,
                        row_count,
                        measures[i].content_size,
                        metrics.cell_quantum,
                    ))
                }
                _ => None,
            };

            sections_out.push(SectionLayout {
                section_idx: i,
                header_bounds,
                aux_bounds,
                body_bounds,
                scrollbar_bounds,
                thumb_bounds,
                collapsed,
                resolved_size: s_main,
            });

            // Header hit regions: actions first (right-to-left so the
            // last-declared action gets the rightmost slot). Then
            // chevron at the leading edge if shown. Title area covers
            // whatever remains.
            push_header_hits(&self.sections[i].header, header_bounds, i, &mut hit_regions);

            // Aux hit region: a single Input / Search / Custom rectangle,
            // or per-action regions for Toolbar.
            if let (Some(aux), Some(ar)) = (&self.sections[i].aux, aux_bounds) {
                if !collapsed {
                    push_aux_hits(aux, ar, i, &mut hit_regions);
                }
            }

            // Body hit region: one rectangle that the host re-tests
            // against the inner body's own hit_test.
            if !collapsed && body_bounds.height > 0.0 && body_bounds.width > 0.0 {
                hit_regions.push((body_bounds, MultiSectionViewHit::Body { section: i }));
            }

            // Scrollbar hit regions. When the body's scroll state is introspectable
            // (Tree, List), split the gutter into TrackBefore / Thumb / TrackAfter so
            // consumers can route page-up and page-down clicks without re-deriving
            // thumb geometry. For overflowing body types without row-based scroll, fall
            // back to a single combined-Thumb region. Hit-region order matters: Thumb
            // first (front-to-back hit_test), then the two tracks.
            if let Some(sb) = scrollbar_bounds {
                if let Some(thumb) = thumb_bounds {
                    hit_regions.push((
                        thumb,
                        MultiSectionViewHit::Scrollbar {
                            section: i,
                            kind: ScrollbarHit::Thumb,
                        },
                    ));
                    let above_h = (thumb.y - sb.y).max(0.0);
                    if above_h > 0.0 {
                        let above = Rect::new(sb.x, sb.y, sb.width, above_h);
                        hit_regions.push((
                            above,
                            MultiSectionViewHit::Scrollbar {
                                section: i,
                                kind: ScrollbarHit::TrackBefore,
                            },
                        ));
                    }
                    let below_y = thumb.y + thumb.height;
                    let below_h = (sb.y + sb.height - below_y).max(0.0);
                    if below_h > 0.0 {
                        let below = Rect::new(sb.x, below_y, sb.width, below_h);
                        hit_regions.push((
                            below,
                            MultiSectionViewHit::Scrollbar {
                                section: i,
                                kind: ScrollbarHit::TrackAfter,
                            },
                        ));
                    }
                } else {
                    hit_regions.push((
                        sb,
                        MultiSectionViewHit::Scrollbar {
                            section: i,
                            kind: ScrollbarHit::Thumb,
                        },
                    ));
                }
            }

            // Divider after this section (not after the last one).
            y += s_main;
            if metrics.divider_size > 0.0 && i + 1 < n && self.allow_resize {
                let d = Rect::new(bounds.x, y, bounds.width, metrics.divider_size);
                dividers.push(DividerBounds {
                    above: i,
                    below: i + 1,
                    bounds: d,
                });
                hit_regions.push((
                    d,
                    MultiSectionViewHit::Divider {
                        above: i,
                        below: i + 1,
                    },
                ));
                y += metrics.divider_size;
            }
        }

        // Panel-level scrollbar (WholePanel mode only). Thumb geometry uses the
        // same canonical fit_thumb helper as per-section scrollbars. The thumb rect
        // is published on the layout (panel_scrollbar_thumb) so callers can read it
        // instead of re-deriving it.
        let (panel_scrollbar, panel_scrollbar_thumb) = match self.scroll_mode {
            ScrollMode::WholePanel => {
                let total_content: f32 = resolved.iter().sum::<f32>() + dividers_total;
                if total_content > bounds.height {
                    let sb_w = metrics.scrollbar_size;
                    let r = Rect::new(
                        bounds.x + bounds.width - sb_w,
                        bounds.y,
                        sb_w,
                        bounds.height,
                    );
                    let min_thumb = panel_thumb_min(&metrics);
                    // Deliberately *not* snapped to `metrics.cell_quantum`
                    // (unlike `compute_thumb_bounds`'s per-section thumb):
                    // a whole-cell `quantize_thumb` pass rounds a
                    // near-full-track thumb *up* to fill the track
                    // exactly, zeroing `travel` and making the panel
                    // scrollbar undraggable under a 1-row overflow — see
                    // `tui_panel_drag_works_in_multi_tree_example_shape`.
                    // The paint side rounds this fractional rect to cells
                    // at render time instead (`tui::multi_section_view::
                    // paint_panel_scrollbar`), same as the per-section
                    // paint path's `.round()` fallback.
                    let (thumb_start, thumb_h) = crate::primitives::scrollbar::fit_thumb(
                        self.panel_scroll,
                        total_content,
                        bounds.height,
                        r.height,
                        min_thumb,
                    );
                    let thumb_y = r.y + thumb_start;
                    if thumb_y > r.y {
                        hit_regions.push((
                            Rect::new(r.x, r.y, r.width, thumb_y - r.y),
                            MultiSectionViewHit::PanelScrollbar {
                                kind: ScrollbarHit::TrackBefore,
                            },
                        ));
                    }
                    let thumb_rect = Rect::new(r.x, thumb_y, r.width, thumb_h);
                    hit_regions.push((
                        thumb_rect,
                        MultiSectionViewHit::PanelScrollbar {
                            kind: ScrollbarHit::Thumb,
                        },
                    ));
                    let thumb_bottom = thumb_y + thumb_h;
                    let track_bottom = r.y + r.height;
                    if thumb_bottom < track_bottom {
                        hit_regions.push((
                            Rect::new(r.x, thumb_bottom, r.width, track_bottom - thumb_bottom),
                            MultiSectionViewHit::PanelScrollbar {
                                kind: ScrollbarHit::TrackAfter,
                            },
                        ));
                    }
                    (Some(r), Some(thumb_rect))
                } else {
                    (None, None)
                }
            }
            ScrollMode::PerSection => (None, None),
        };

        MultiSectionViewLayout {
            bounds,
            axis: Axis::Vertical,
            scroll_mode: self.scroll_mode,
            sections: sections_out,
            dividers,
            panel_scrollbar,
            panel_scrollbar_thumb,
            hit_regions,
        }
    }

    /// Apply a divider drag (Q3 — Fixed-on-drag policy).
    ///
    /// `delta` is the signed main-axis distance the divider moved
    /// (positive = section `above` grew, section `below` shrank).
    /// Both adjacent sections become `SectionSize::Fixed(measured)`,
    /// honouring their `min_size`/`max_size`.
    ///
    /// Returns `true` if either section's size changed; `false` if
    /// `delta` was clamped to zero (already at the boundary).
    pub fn resize_divider(
        &mut self,
        above: usize,
        below: usize,
        current_above: f32,
        current_below: f32,
        delta: f32,
    ) -> bool {
        if above >= self.sections.len() || below >= self.sections.len() {
            return false;
        }
        // Clamp delta against both sections' min/max.
        let (lo_above, hi_above) = size_bounds(&self.sections[above]);
        let (lo_below, hi_below) = size_bounds(&self.sections[below]);
        let max_grow_above = hi_above - current_above;
        let max_shrink_above = current_above - lo_above;
        let max_grow_below = hi_below - current_below;
        let max_shrink_below = current_below - lo_below;
        let mut d = delta;
        if d > 0.0 {
            d = d.min(max_grow_above).min(max_shrink_below);
        } else if d < 0.0 {
            d = (-d).min(max_shrink_above).min(max_grow_below).neg();
        }
        if d == 0.0 {
            return false;
        }
        let new_above = (current_above + d).round() as u16;
        let new_below = (current_below - d).round() as u16;
        self.sections[above].size = SectionSize::Fixed(new_above);
        self.sections[below].size = SectionSize::Fixed(new_below);
        true
    }
}

// ── Internal helpers ───────────────────────────────────────────────────────

trait FloatNeg {
    fn neg(self) -> Self;
}
impl FloatNeg for f32 {
    fn neg(self) -> Self {
        -self
    }
}

fn apply_min_max(s: &Section, raw: f32) -> f32 {
    let mut v = raw;
    if let Some(min) = s.min_size {
        v = v.max(min as f32);
    }
    if let Some(max) = s.max_size {
        v = v.min(max as f32);
    }
    v
}

fn size_bounds(s: &Section) -> (f32, f32) {
    let lo = s.min_size.map(|m| m as f32).unwrap_or(0.0);
    let hi = s.max_size.map(|m| m as f32).unwrap_or(f32::INFINITY);
    (lo, hi)
}

/// Minimum thumb height for the panel-level scrollbar, in the same units
/// the rest of the layout uses (cells for TUI, pixels for GTK).
///
/// `cell_quantum > 0.0` flags TUI: the painter clamps thumb height to 1 cell
/// (`.max(1)` in `paint_panel_scrollbar`), so we mirror that here. GTK keeps
/// the historical 8-pixel floor (clamped up to `scrollbar_size` when the
/// gutter is wider).
///
/// Exposed `pub(crate)` so drag init can compute the same `thumb_h` the
/// layout did, keeping drag travel consistent with the painted thumb's track
/// distance.
pub(crate) fn panel_thumb_min(metrics: &MsvLayoutMetrics) -> f32 {
    if metrics.cell_quantum > 0.0 {
        metrics.cell_quantum
    } else {
        metrics.scrollbar_size.max(8.0)
    }
}

fn body_overflows(s: &Section, content: f32, body_main: f32) -> bool {
    // Empty/Custom never claim overflow — host paints whatever it wants.
    match &s.body {
        SectionBody::Empty(_) | SectionBody::Custom(_) => false,
        _ => content > body_main + 0.5, // tolerate sub-cell rounding
    }
}

/// Inner body's scroll state when introspectable. Returns
/// `(scroll_offset_rows, row_count)` for body types that carry a
/// row-based `scroll_offset` field. `None` for bodies without
/// row-based scroll (`Form`, `Terminal`, `MessageList`, `Text`,
/// `Empty`, `Custom`); the layout falls back to a single
/// combined-Thumb hit region for those.
///
/// The primitive introspects the body enum directly rather
/// than threading a host-supplied scroll measure through every
/// `MultiSectionView::layout` call. The scroll state already lives
/// on the inner primitive — there's no second source of truth.
fn body_scroll_state(body: &SectionBody) -> Option<(usize, usize)> {
    match body {
        SectionBody::Tree(t) => Some((t.scroll_offset, t.rows.len())),
        SectionBody::List(l) => {
            let title_row = if l.title.is_some() { 1 } else { 0 };
            Some((l.scroll_offset, l.items.len() + title_row))
        }
        SectionBody::Table(t) => Some((t.scroll_offset, t.row_count())),
        _ => None,
    }
}

/// Snap a [`crate::fit_thumb`] result to whole `cell_quantum` units so
/// paint (which rounds to integer cells in TUI) and hit-test (which
/// otherwise sees raw fractional bounds) agree exactly. A no-op when
/// `cell_quantum <= 0.0` (GTK's fractional-pixel bounds pass through
/// unchanged).
///
/// Used by [`compute_thumb_bounds`] (per-section scrollbars) only.
/// *Not* used for the panel-level scrollbar — see the "Deliberately
/// not snapped" note at that branch's `fit_thumb` call in
/// `MultiSectionView::layout_vertical` for why quantising a
/// near-full-track panel thumb would zero out drag `travel`. Panel
/// paint rounds its fractional rect to cells at render time instead
/// (`tui::multi_section_view::paint_panel_scrollbar`).
pub(crate) fn quantize_thumb(
    thumb_start: f32,
    thumb_len: f32,
    track_len: f32,
    cell_quantum: f32,
) -> (f32, f32) {
    if cell_quantum <= 0.0 {
        return (thumb_start, thumb_len);
    }
    let q = cell_quantum;
    let start_q = (thumb_start / q).floor() as i32;
    let end_q = ((thumb_start + thumb_len) / q).ceil() as i32;
    let max_end_q = (track_len / q).round() as i32;
    let end_q = end_q.min(max_end_q);
    let len_q = (end_q - start_q).max(1);
    let start_q = start_q.min(max_end_q - len_q).max(0);
    (start_q as f32 * q, len_q as f32 * q)
}

/// Compute thumb bounds for a per-section scrollbar.
///
/// Shares [`crate::fit_thumb`] with the panel-level scrollbar (see the
/// `fit_thumb` call in the `WholePanel` branch of
/// `MultiSectionView::layout_vertical`) so both kinds of scrollbar size
/// and position their thumb identically. Unlike the panel-level branch,
/// this additionally snaps to `cell_quantum` via [`quantize_thumb`] when
/// set, so paint and hit-test agree on integer cells (TUI) — per-section
/// thumbs don't have the panel scrollbar's near-full-track drag-`travel`
/// concern (see `quantize_thumb`'s doc), so there's no reason not to.
/// Falls through to fractional bounds when `cell_quantum == 0.0` (GTK).
fn compute_thumb_bounds(
    gutter: Rect,
    scroll_rows: usize,
    row_count: usize,
    content_size: f32,
    cell_quantum: f32,
) -> Rect {
    if row_count == 0 || gutter.height <= 0.0 || content_size <= 0.0 {
        return gutter;
    }
    // Convert row-indexed scroll into the same main-axis units as
    // content_size: row_main_unit = content_size / row_count.
    let row_main_unit = content_size / row_count as f32;
    let scroll_main = scroll_rows as f32 * row_main_unit;
    let visible = gutter.height; // viewport main-axis size = gutter height
    let track_len = gutter.height;
    let min_thumb_len = if cell_quantum > 0.0 {
        cell_quantum
    } else {
        1.0
    };
    let (thumb_start, thumb_len) = crate::primitives::scrollbar::fit_thumb(
        scroll_main,
        content_size,
        visible,
        track_len,
        min_thumb_len,
    );
    let (thumb_start, thumb_len) = quantize_thumb(thumb_start, thumb_len, track_len, cell_quantum);
    Rect::new(gutter.x, gutter.y + thumb_start, gutter.width, thumb_len)
}

/// Per-section main-axis sizes for `ScrollMode::PerSection`, resolved by
/// the shared stack solver [`resolve_main_axis_sizes`].
///
/// A collapsed section is a `Content` child whose content is its header
/// chrome alone; a `Content` section's content is its chrome plus its
/// body. Every `Percent`/`Weight`/`EqualShare` section is floored at its
/// chrome cost so it never resolves smaller than its own header. A section
/// whose `min_size` exceeds its `max_size` resolves to `max_size`, so its
/// `min` is capped at `max` before the solver's min-wins clamp sees it.
fn resolve_per_section_sizes(
    sections: &[Section],
    measures: &[SectionMeasure],
    chrome_cost: &[f32],
    container_main: f32,
    usable_main: f32,
) -> Vec<f32> {
    let specs: Vec<MainAxisSpec> = sections
        .iter()
        .zip(measures)
        .zip(chrome_cost)
        .map(|((section, measure), &chrome)| {
            let max = section.max_size.map(f32::from);
            let min = section
                .min_size
                .map(|m| max.map_or(f32::from(m), |max| f32::from(m).min(max)));
            let (size, content) = if section.collapsed {
                (SectionSize::Content, chrome)
            } else if section.size == SectionSize::Content {
                (SectionSize::Content, chrome + measure.content_size)
            } else {
                (section.size, 0.0)
            };
            MainAxisSpec {
                size,
                min,
                max,
                content,
                floor: chrome,
            }
        })
        .collect();
    resolve_main_axis_sizes(&specs, container_main, usable_main)
}

fn push_header_hits(
    header: &SectionHeader,
    bounds: Rect,
    section: usize,
    out: &mut Vec<(Rect, MultiSectionViewHit)>,
) {
    // Estimated chevron width (1 unit). The exact glyph width is
    // backend-dependent; this is a hit-test approximation that matches
    // typical 1-cell or icon-width footprints.
    let chevron_w = if header.show_chevron { 2.0 } else { 0.0 };

    // Action buttons: right-to-left, 2 units each (icon + spacing).
    // Disabled actions don't reserve a hit region — clicks fall through
    // to TitleArea.
    let action_w = 2.0;
    let mut right_cursor = bounds.x + bounds.width;
    for action in header.actions.iter().rev() {
        if !action.enabled {
            continue;
        }
        let r = Rect::new(right_cursor - action_w, bounds.y, action_w, bounds.height);
        out.push((
            r,
            MultiSectionViewHit::Header {
                section,
                kind: HeaderHit::Action(action.id.clone()),
            },
        ));
        right_cursor -= action_w;
    }

    // Chevron region (leading edge).
    if header.show_chevron {
        let r = Rect::new(bounds.x, bounds.y, chevron_w, bounds.height);
        out.push((
            r,
            MultiSectionViewHit::Header {
                section,
                kind: HeaderHit::Chevron,
            },
        ));
    }

    // TitleArea covers the strip between chevron and the leftmost
    // enabled action button.
    let title_x = bounds.x + chevron_w;
    let title_w = (right_cursor - title_x).max(0.0);
    if title_w > 0.0 {
        let r = Rect::new(title_x, bounds.y, title_w, bounds.height);
        out.push((
            r,
            MultiSectionViewHit::Header {
                section,
                kind: HeaderHit::TitleArea,
            },
        ));
    }
}

fn push_aux_hits(
    aux: &SectionAux,
    bounds: Rect,
    section: usize,
    out: &mut Vec<(Rect, MultiSectionViewHit)>,
) {
    match aux {
        SectionAux::Input(_) | SectionAux::Search(_) => {
            out.push((
                bounds,
                MultiSectionViewHit::Aux {
                    section,
                    kind: AuxHit::Input,
                },
            ));
        }
        SectionAux::Toolbar(actions) => {
            let action_w = 2.0;
            let mut x = bounds.x;
            for a in actions {
                if !a.enabled {
                    x += action_w;
                    continue;
                }
                let r = Rect::new(x, bounds.y, action_w, bounds.height);
                out.push((
                    r,
                    MultiSectionViewHit::Aux {
                        section,
                        kind: AuxHit::Action(a.id.clone()),
                    },
                ));
                x += action_w;
            }
        }
        SectionAux::Custom(_) => {
            out.push((
                bounds,
                MultiSectionViewHit::Aux {
                    section,
                    kind: AuxHit::Custom,
                },
            ));
        }
    }
}

// ── Metrics and body measurement ───────────────────────────────────────────

/// The [`MsvLayoutMetrics`] a pixel surface lays a view out with at
/// `line_height`: a header `1.4 ×` the line height, an 8px scrollbar
/// gutter, a 1px divider when sections are resizable, and no cell
/// quantisation.
pub fn pixel_msv_metrics(line_height: f64, allow_resize: bool) -> MsvLayoutMetrics {
    MsvLayoutMetrics {
        header_size: (line_height * 1.4) as f32,
        divider_size: if allow_resize { 1.0 } else { 0.0 },
        scrollbar_size: 8.0,
        cell_quantum: 0.0,
    }
}

/// The [`MsvLayoutMetrics`] a cell grid lays a view out with: one cell
/// per header row, scrollbar column and divider (the divider only when
/// sections are resizable), and section sizes snapped to whole cells so
/// paint and hit-test agree on every row.
pub fn cell_msv_metrics(allow_resize: bool) -> MsvLayoutMetrics {
    MsvLayoutMetrics {
        header_size: 1.0,
        divider_size: if allow_resize { 1.0 } else { 0.0 },
        scrollbar_size: 1.0,
        cell_quantum: 1.0,
    }
}

/// One section's body content size and aux row size at `line_height` —
/// whole cells when `line_height` is `1.0`, pixels otherwise — with every
/// body laid out at that same line height.
///
/// Each row-based body measures the rows its own widget lays out: a
/// tree's [`crate::types::Decoration::Header`] rows `1.2 ×` the line
/// height and every other row its [`crate::types::TreeStyle::row_height`]
/// when set on a pixel surface, else `1.4 ×`; a list's title and each
/// item one line height; a form field or empty-state row `1.4 ×`; a text
/// line one line height; each message one header line plus at least one
/// text line. The aux row is `1.4 ×`. Every multiple is rounded. Terminal
/// and custom bodies report no natural size.
pub fn msv_body_measure(
    body: &SectionBody,
    aux: &Option<SectionAux>,
    line_height: f64,
) -> SectionMeasure {
    BodyLineHeights::uniform(line_height as f32).measure(body, aux)
}

/// The line heights a section's body and aux row are laid out at: the
/// chrome line height the headers, the aux row and this module's own
/// text and empty-state painters use; the row line height a tree, list,
/// form or chart body lays its rows out at; and the editor line height a
/// message list lays its lines out at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct BodyLineHeights {
    pub(crate) chrome: f32,
    pub(crate) rows: f32,
    pub(crate) editor: f32,
    /// Whether these line heights lay a cell grid out (one cell per row,
    /// a `1 ×` table header) rather than a pixel surface (a `1.2 ×` table
    /// header) — [`DataTable::measured_height`]'s `cells` flag.
    ///
    /// [`DataTable::measured_height`]: crate::primitives::data_table::DataTable::measured_height
    pub(crate) cells: bool,
}

impl BodyLineHeights {
    /// One line height for every part — a cell grid, or a host that lays
    /// a view out at a single metric. `line_height <= 1.0` is treated as
    /// the cell-grid convention, the same guard
    /// [`crate::primitives::data_table::DataTable`]'s own
    /// `effective_row_height` and [`crate::primitive::LayoutCtx::resolve_row_height`]
    /// use.
    pub(crate) fn uniform(line_height: f32) -> Self {
        Self {
            chrome: line_height,
            rows: line_height,
            editor: line_height,
            cells: line_height <= 1.0,
        }
    }

    /// The line heights `ctx` lays a view's chrome and bodies out at.
    #[cfg(any(
        feature = "gtk",
        feature = "tui",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    ))]
    pub(crate) fn of(ctx: &crate::primitive::LayoutCtx) -> Self {
        Self {
            chrome: ctx.chrome_line_height(),
            rows: ctx.line_height,
            editor: ctx.editor_line_height(),
            cells: ctx.units() == crate::primitive::Units::Cells,
        }
    }

    /// `body`'s content size and `aux`'s row size at these line heights.
    pub(crate) fn measure(&self, body: &SectionBody, aux: &Option<SectionAux>) -> SectionMeasure {
        let chrome = self.chrome as f64;
        let rows = self.rows as f64;
        let aux_size = if aux.is_some() {
            (chrome * 1.4).round() as f32
        } else {
            0.0
        };
        let row_item_h = (rows * 1.4).round() as f32;
        let content_size = match body {
            SectionBody::Tree(t) => t
                .rows
                .iter()
                .map(|row| {
                    crate::primitives::layout_metrics::tree_row_height(t, &row.decoration, rows)
                })
                .sum(),
            SectionBody::List(l) => {
                let title_h = if l.title.is_some() { self.rows } else { 0.0 };
                title_h + l.items.len() as f32 * self.rows
            }
            // Mirrors `DataTable`'s own `Primitive::measure`: the header,
            // every row of the real collection (`row_count`, not
            // `rows.len()`, so a windowed table counts its full collection),
            // the footer and the border frame, all at the resolved row
            // height.
            SectionBody::Table(t) => t.measured_height(self.rows, self.cells),
            SectionBody::Form(f) => f.fields.len() as f32 * row_item_h,
            SectionBody::Chart(c) => {
                if matches!(c.kind, crate::primitives::chart::ChartKind::Sparkline) {
                    self.rows
                } else {
                    row_item_h * 8.0
                }
            }
            SectionBody::MessageList(m) => m
                .rows
                .iter()
                .map(|r| {
                    let lines = r.text.lines().count().max(1) as f32;
                    self.editor + lines * self.editor
                })
                .sum(),
            SectionBody::Terminal(_) => 0.0,
            SectionBody::Text(lines) => lines.len() as f32 * self.chrome,
            SectionBody::Empty(_) => (chrome * 1.4).round() as f32 * 4.0,
            SectionBody::Custom(_) => 0.0,
        };
        SectionMeasure {
            content_size,
            aux_size,
        }
    }
}

/// The chrome layout a pixel surface resolves for `view` in `bounds` at
/// `line_height` — [`pixel_msv_metrics`] plus [`msv_body_measure`], the
/// chrome and every body at that one line height.
///
/// A host painting through a backend gets the exact painted geometry,
/// with each body measured at the row and editor line heights the
/// backend lays it out at, from the view's own [`Primitive::layout`]
/// ([`crate::DrawsPrimitives::layout_primitive`]).
///
/// [`Primitive::layout`]: crate::primitive::Primitive::layout
pub fn pixel_msv_layout(
    view: &MultiSectionView,
    bounds: Rect,
    line_height: f64,
) -> MultiSectionViewLayout {
    let metrics = pixel_msv_metrics(line_height, view.allow_resize);
    let heights = BodyLineHeights::uniform(line_height as f32);
    view.layout(bounds, metrics, |i| {
        heights.measure(&view.sections[i].body, &view.sections[i].aux)
    })
}

/// The chrome layout a cell grid resolves for `view` in `bounds` —
/// [`cell_msv_metrics`] plus [`msv_body_measure`] at one cell per line.
pub fn cell_msv_layout(view: &MultiSectionView, bounds: Rect) -> MultiSectionViewLayout {
    let metrics = cell_msv_metrics(view.allow_resize);
    view.layout(bounds, metrics, |i| {
        msv_body_measure(&view.sections[i].body, &view.sections[i].aux, 1.0)
    })
}

// ── Contract layout ────────────────────────────────────────────────────────

#[cfg(feature = "tui")]
pub(crate) use contract_layout::clip_rows;
#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
pub use contract_layout::{MultiSectionViewPrimitiveLayout, SectionBodyLayout, SectionBodyView};

#[cfg(any(
    feature = "gtk",
    feature = "tui",
    feature = "win",
    all(feature = "macos", target_os = "macos")
))]
mod contract_layout {
    use super::{cell_msv_layout, pixel_msv_metrics, BodyLineHeights};
    use crate::event::Rect;
    use crate::primitive::{LayoutCtx, Primitive, Units};
    use crate::primitives::chart::ChartPrimitiveLayout;
    use crate::primitives::data_table::DataTablePrimitiveLayout;
    use crate::primitives::form::FormPrimitiveLayout;
    use crate::primitives::list::ListViewPrimitiveLayout;
    use crate::primitives::message_list::MessageListLayout;
    use crate::primitives::multi_section_view::{
        MultiSectionView, MultiSectionViewHit, MultiSectionViewLayout, SectionBody, SectionLayout,
    };
    use crate::primitives::terminal::TerminalLayout;
    use crate::primitives::tree::TreeViewPrimitiveLayout;

    /// [`Primitive::Layout`] for a [`MultiSectionView`]: the chrome layout
    /// every host already hit-tests against, plus the layout each visible
    /// body resolved through its own widget's [`Primitive::layout`].
    #[derive(Debug, Clone, PartialEq)]
    #[non_exhaustive]
    pub struct MultiSectionViewPrimitiveLayout {
        /// Header, aux, body, scrollbar and divider bounds, in the frame
        /// the view was laid out in.
        pub chrome: MultiSectionViewLayout,
        /// The unit the layout was resolved in.
        pub units: Units,
        /// One standard row in [`Self::units`]: the step a wheel notch and
        /// a panel arrow key scroll by.
        pub line_height: f32,
        /// One character advance in [`Self::units`], which places the
        /// caret under a click in an aux input.
        pub char_width: f32,
        /// One entry per section, indexed like
        /// [`MultiSectionView::sections`]: the body's own layout, or
        /// `None` when the section is collapsed, its body is off screen,
        /// or the host paints it ([`SectionBody::Custom`]).
        pub bodies: Vec<Option<SectionBodyView>>,
        /// The line heights every section's body was measured at.
        pub(crate) body_line_heights: BodyLineHeights,
    }

    impl MultiSectionViewPrimitiveLayout {
        /// Which chrome region contains the absolute point `(x, y)` — see
        /// [`MultiSectionViewLayout::hit_test`].
        pub fn hit_test(&self, x: f32, y: f32) -> MultiSectionViewHit {
            self.chrome.hit_test(x, y)
        }

        /// The resolved chrome bounds of section `idx`.
        pub fn section(&self, idx: usize) -> Option<&SectionLayout> {
            self.chrome.sections.get(idx)
        }

        /// The resolved body of section `idx`, when it has one.
        pub fn body(&self, idx: usize) -> Option<&SectionBodyView> {
            self.bodies.get(idx).and_then(Option::as_ref)
        }

        /// Total main-axis content height of the panel and the largest
        /// panel scroll it allows.
        pub(crate) fn panel_extent(&self) -> (f32, f32) {
            let chrome = &self.chrome;
            let total: f32 = chrome.sections.iter().map(|s| s.resolved_size).sum::<f32>()
                + chrome.dividers.iter().map(|d| d.bounds.height).sum::<f32>();
            (total, (total - chrome.bounds.height).max(0.0))
        }
    }

    /// One visible section body: where its widget was laid out, what part
    /// of that is on screen, and the widget's own layout.
    #[derive(Debug, Clone, PartialEq)]
    #[non_exhaustive]
    pub struct SectionBodyView {
        /// The rect the body widget was laid out in, in absolute
        /// coordinates; a forwarded pointer event is made local to it.
        pub rect: Rect,
        /// The part of [`Self::rect`] inside the view's bounds — the clip
        /// the body paints inside.
        pub clip: Rect,
        /// The descriptor the body was laid out and painted from when it
        /// differs from the section's own: a tree or list whose scrollbar
        /// the section's gutter already draws, or one whose rows scroll
        /// past a clipped top edge on a cell grid. `None` paints the
        /// section's own body.
        pub body: Option<SectionBody>,
        /// The body widget's own resolved layout.
        pub layout: SectionBodyLayout,
    }

    /// A section body's own [`Primitive::Layout`], one variant per body
    /// widget; `Text` and `Empty` bodies carry the rect this module's own
    /// painters fill.
    #[derive(Debug, Clone, PartialEq)]
    #[non_exhaustive]
    pub enum SectionBodyLayout {
        Tree(TreeViewPrimitiveLayout),
        List(ListViewPrimitiveLayout),
        Table(DataTablePrimitiveLayout),
        Form(FormPrimitiveLayout),
        Terminal(TerminalLayout),
        MessageList(MessageListLayout),
        Chart(ChartPrimitiveLayout),
        Text(Rect),
        Empty(Rect),
    }

    /// The part of `r` that lies between `top` and `bottom`, or `None`
    /// when none of it does.
    pub(crate) fn clip_rows(r: Rect, top: f32, bottom: f32) -> Option<Rect> {
        let r_bottom = r.y + r.height;
        if r.height <= 0.0 || r_bottom <= top || r.y >= bottom {
            return None;
        }
        let y = r.y.max(top);
        let h = r_bottom.min(bottom) - y;
        (h > 0.0).then(|| Rect::new(r.x, y, r.width, h))
    }

    impl MultiSectionView {
        /// The contract layout for `rect`: the chrome layout in `ctx`'s
        /// units, then every expanded, on-screen body laid out through its
        /// own widget.
        pub(crate) fn resolve_layout(
            &self,
            ctx: &LayoutCtx,
            rect: Rect,
        ) -> MultiSectionViewPrimitiveLayout {
            let units = ctx.units();
            let (chrome, line_height, char_width, body_line_heights) = match units {
                Units::Cells => (
                    cell_msv_layout(self, rect),
                    1.0,
                    1.0,
                    BodyLineHeights::uniform(1.0),
                ),
                _ => {
                    let heights = BodyLineHeights::of(ctx);
                    (
                        self.pixel_layout(ctx, rect, heights),
                        heights.chrome,
                        ctx.char_width,
                        heights,
                    )
                }
            };
            let bodies = chrome
                .sections
                .iter()
                .map(|s| self.body_view(ctx, units, &chrome, s))
                .collect();
            MultiSectionViewPrimitiveLayout {
                chrome,
                units,
                line_height,
                char_width,
                bodies,
                body_line_heights,
            }
        }

        /// The pixel chrome layout for `rect`: headers and aux rows at
        /// the chrome line height, and each body measured at the line
        /// heights `ctx` lays it out at — a form by laying it out through
        /// its own [`Primitive::measure`], since its field rows are sized
        /// per field kind.
        fn pixel_layout(
            &self,
            ctx: &LayoutCtx,
            rect: Rect,
            heights: BodyLineHeights,
        ) -> MultiSectionViewLayout {
            let metrics = pixel_msv_metrics(heights.chrome as f64, self.allow_resize);
            self.layout(rect, metrics, |i| {
                let section = &self.sections[i];
                let mut measure = heights.measure(&section.body, &section.aux);
                if let SectionBody::Form(f) = &section.body {
                    let avail = crate::primitive::Size::new(rect.width, f32::INFINITY);
                    if let Some(h) = Primitive::measure(f, ctx, avail).height {
                        measure.content_size = h;
                    }
                }
                measure
            })
        }

        fn body_view(
            &self,
            ctx: &LayoutCtx,
            units: Units,
            chrome: &MultiSectionViewLayout,
            s: &SectionLayout,
        ) -> Option<SectionBodyView> {
            if s.collapsed || s.body_bounds.width <= 0.0 || s.body_bounds.height <= 0.0 {
                return None;
            }
            let section = &self.sections[s.section_idx];
            let top = chrome.bounds.y;
            let clip = clip_rows(s.body_bounds, top, top + chrome.bounds.height)?;
            // A cell grid cannot clip a body mid-row, so a body scrolled
            // past the top edge is laid out in its visible rows only, with
            // the hidden rows added to its own scroll offset.
            let (rect, skipped) = match units {
                Units::Cells => (clip, (clip.y - s.body_bounds.y).round().max(0.0) as usize),
                _ => (s.body_bounds, 0),
            };
            // The section's gutter draws the scrollbar for a tree or list
            // body, so the body widget does not draw a second one.
            let gutter = s.scrollbar_bounds.is_some();
            // On a cell grid, a tree only needs an owned, adjusted copy
            // when `skipped > 0` shifts its `scroll_offset` — suppressing
            // its own gutter-duplicated scrollbar is a `layout`-only
            // concern there (`TreeView::paint_cells` reads
            // `layout.vscrollbar`, never the descriptor's style), so
            // `layout_with_scrollbar_override` below gets it without
            // cloning every row. A pixel surface's shared painter still
            // re-derives its scrollbar from the descriptor's own style at
            // paint time, so it keeps needing the clone.
            let cells = units == Units::Cells;
            let adjusted = match &section.body {
                SectionBody::Tree(t) if skipped > 0 => {
                    let mut t = t.clone();
                    if !cells {
                        t.style.show_scrollbar &= !gutter;
                    }
                    t.scroll_offset = t.scroll_offset.saturating_add(skipped);
                    Some(SectionBody::Tree(t))
                }
                SectionBody::Tree(t) if !cells && gutter && t.style.show_scrollbar => {
                    let mut t = t.clone();
                    t.style.show_scrollbar = false;
                    Some(SectionBody::Tree(t))
                }
                SectionBody::List(l) if (gutter && l.show_v_scrollbar) || skipped > 0 => {
                    let mut l = l.clone();
                    l.show_v_scrollbar &= !gutter;
                    l.scroll_offset = l.scroll_offset.saturating_add(skipped);
                    Some(SectionBody::List(l))
                }
                // Unlike `List`'s title, a table's header stays pinned
                // (sticky) rather than scrolling away with `skipped` — the
                // header names the columns the scrolled rows still belong
                // to, so it stays on screen deliberately.
                SectionBody::Table(t) if (gutter && t.show_scrollbar) || skipped > 0 => {
                    let mut t = t.clone();
                    t.show_scrollbar &= !gutter;
                    t.scroll_offset = t.scroll_offset.saturating_add(skipped);
                    Some(SectionBody::Table(t))
                }
                _ => None,
            };
            let body = adjusted.as_ref().unwrap_or(&section.body);
            let layout = match body {
                SectionBody::Tree(t) if cells && gutter && t.style.show_scrollbar => {
                    SectionBodyLayout::Tree(t.layout_with_scrollbar_override(
                        ctx,
                        rect,
                        Some(false),
                    ))
                }
                SectionBody::Tree(t) => SectionBodyLayout::Tree(Primitive::layout(t, ctx, rect)),
                SectionBody::List(l) => SectionBodyLayout::List(Primitive::layout(l, ctx, rect)),
                SectionBody::Table(t) => SectionBodyLayout::Table(Primitive::layout(t, ctx, rect)),
                SectionBody::Form(f) => SectionBodyLayout::Form(Primitive::layout(f, ctx, rect)),
                SectionBody::Terminal(t) => {
                    SectionBodyLayout::Terminal(Primitive::layout(t, ctx, rect))
                }
                SectionBody::MessageList(m) => {
                    SectionBodyLayout::MessageList(Primitive::layout(m, ctx, rect))
                }
                SectionBody::Chart(c) => SectionBodyLayout::Chart(Primitive::layout(c, ctx, rect)),
                SectionBody::Text(_) => SectionBodyLayout::Text(rect),
                SectionBody::Empty(_) => SectionBodyLayout::Empty(rect),
                SectionBody::Custom(_) => return None,
            };
            Some(SectionBodyView {
                rect,
                clip,
                body: adjusted,
                layout,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::message_list::{MessageList, MessageRow};
    use crate::primitives::tree::{TreeRow, TreeView};
    use crate::types::{Color, Decoration, SelectionMode, StyledText, TreeStyle, WidgetId};

    /// A message measures one header line plus at least one text line in
    /// both units, so an empty message reserves the same rows on a cell
    /// grid as on a pixel surface.
    #[test]
    fn an_empty_message_measures_two_lines_in_cells_and_pixels() {
        let body = SectionBody::MessageList(MessageList {
            id: WidgetId::new("msgs"),
            rows: vec![MessageRow::new("", Color::rgb(255, 255, 255), 0.0)],
            scroll_top: 0,
        });
        assert_eq!(msv_body_measure(&body, &None, 1.0).content_size, 2.0);
        assert_eq!(msv_body_measure(&body, &None, 20.0).content_size, 40.0);
    }

    #[test]
    fn message_list_measures_its_real_height() {
        let body = SectionBody::MessageList(MessageList {
            id: WidgetId::new("msgs"),
            rows: vec![MessageRow::new(
                "line one\nline two",
                Color::rgb(255, 255, 255),
                0.0,
            )],
            scroll_top: 0,
        });
        assert_eq!(
            msv_body_measure(&body, &None, 20.0).content_size,
            20.0 + 2.0 * 20.0
        );
    }

    fn tree_row(path: Vec<u16>, text: &str, decoration: Decoration) -> TreeRow {
        TreeRow {
            path,
            indent: 0,
            icon: None,
            text: StyledText::plain(text),
            badge: None,
            is_expanded: None,
            decoration,
            edit: None,
            actions: Vec::new(),
        }
    }

    /// A tree of one header row and one child row.
    fn header_and_one_child() -> TreeView {
        TreeView {
            id: WidgetId::new("tree"),
            rows: vec![
                tree_row(vec![0], "Milestone", Decoration::Header),
                tree_row(vec![0, 0], "#101", Decoration::Normal),
            ],
            selection_mode: SelectionMode::Single,
            selected_path: None,
            scroll_offset: 0,
            items_window: None,
            scroll_px: None,
            style: TreeStyle::default(),
            has_focus: false,
        }
    }

    /// A tree body measures each row at the height its own layout gives
    /// it, so the measure is the bottom of its last laid-out row.
    #[test]
    fn a_tree_measures_the_rows_its_layout_stacks() {
        let tree = header_and_one_child();
        let layout = crate::primitives::layout_metrics::pixel_tree_layout(
            &tree,
            Rect::new(0.0, 0.0, 200.0, 1000.0),
            22.0,
            8.0,
        );
        let last = layout.visible_rows.last().expect("rows laid out").bounds;
        let body = SectionBody::Tree(tree);
        assert_eq!(
            msv_body_measure(&body, &None, 22.0).content_size,
            last.y + last.height
        );
    }

    #[test]
    fn a_tree_measures_its_style_row_height_on_pixels_but_not_on_cells() {
        let mut tree = header_and_one_child();
        tree.style.row_height = Some(40);
        let body = SectionBody::Tree(tree);
        assert_eq!(
            msv_body_measure(&body, &None, 20.0).content_size,
            24.0 + 40.0
        );
        assert_eq!(msv_body_measure(&body, &None, 1.0).content_size, 2.0);
    }

    #[test]
    fn a_list_measures_one_line_height_per_title_and_item() {
        use crate::primitives::list::{ListItem, ListView};
        let list = ListView {
            id: WidgetId::new("list"),
            title: Some(StyledText::plain("title")),
            items: (0..3)
                .map(|i| ListItem {
                    text: StyledText::plain(format!("item {i}")),
                    icon: None,
                    detail: None,
                    decoration: Decoration::Normal,
                })
                .collect(),
            selected_idx: 0,
            scroll_offset: 0,
            items_window: None,
            scroll_px: None,
            has_focus: false,
            bordered: false,
            h_scroll: 0,
            max_content_width: None,
            show_v_scrollbar: true,
            striped: false,
        };
        let body = SectionBody::List(list);
        assert_eq!(msv_body_measure(&body, &None, 20.0).content_size, 80.0);
        assert_eq!(msv_body_measure(&body, &None, 1.0).content_size, 4.0);
    }

    /// The contract layout measures a content-sized tree section at the
    /// row line height its tree is laid out at — the chrome line height
    /// floored at `Style::row_height` — not the chrome line height the
    /// headers use, so the section's body holds every row the tree lays
    /// out.
    #[cfg(any(
        feature = "gtk",
        feature = "tui",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    ))]
    #[test]
    fn a_content_tree_section_holds_every_row_its_tree_lays_out() {
        use crate::primitive::{LayoutCtx, Primitive};
        use crate::primitives::multi_section_view::{
            Axis, ScrollMode, SectionBodyLayout, SectionHeader, SectionSize,
        };

        let view = MultiSectionView {
            id: WidgetId::new("view"),
            sections: vec![Section {
                id: "repo".into(),
                header: SectionHeader {
                    title: StyledText::plain("REPO"),
                    show_chevron: true,
                    ..Default::default()
                },
                body: SectionBody::Tree(header_and_one_child()),
                aux: None,
                size: SectionSize::Content,
                collapsed: false,
                min_size: None,
                max_size: None,
            }],
            active_section: None,
            axis: Axis::Vertical,
            allow_resize: false,
            allow_collapse: true,
            scroll_mode: ScrollMode::WholePanel,
            has_focus: false,
            panel_scroll: 0.0,
        };
        // A chrome font 18px tall under the default 22px row floor.
        let ctx = LayoutCtx::new(22.0, 8.0, false).with_chrome_line_height(18.0);
        let layout = Primitive::layout(&view, &ctx, Rect::new(0.0, 0.0, 300.0, 600.0));
        let section = layout.section(0).expect("section laid out");
        let body = layout.body(0).expect("body laid out");
        let SectionBodyLayout::Tree(tree) = &body.layout else {
            panic!("tree body");
        };
        let rows = &tree.layout.visible_rows;
        assert_eq!(rows.len(), 2);
        let last = rows.last().unwrap().bounds;
        let pitch =
            crate::primitives::layout_metrics::tree_row_pitch(&header_and_one_child(), 22.0);
        assert!(
            (last.height - pitch as f32).abs() < 1e-3,
            "the child row is clipped to {} of its {pitch}",
            last.height
        );
        // Tree rows are laid out relative to the body's own top edge.
        assert!((section.body_bounds.height - (last.y + last.height)).abs() < 1e-3);
    }

    fn bordered_footer_table() -> crate::primitives::data_table::DataTable {
        use crate::primitives::data_table::{Column, ColumnAlign, ColumnWidth, DataRow, DataTable};
        DataTable {
            id: WidgetId::new("table"),
            columns: vec![Column {
                detail: None,
                title: "Name".to_string(),
                width: ColumnWidth::default(),
                align: ColumnAlign::default(),
            }],
            rows: (0..3)
                .map(|i| DataRow {
                    cells: vec![StyledText::plain(format!("row{i}"))],
                    decoration: Decoration::Normal,
                })
                .collect(),
            selected_idx: None,
            selection_mode: SelectionMode::Single,
            selected_indices: Vec::new(),
            scroll_offset: 0,
            items_window: None,
            scroll_px: None,
            sort: None,
            has_focus: false,
            show_scrollbar: true,
            min_total_width: None,
            h_scroll: 0.0,
            column_overrides: Vec::new(),
            footer: Some(DataRow {
                cells: vec![StyledText::plain("3 rows")],
                decoration: Decoration::Normal,
            }),
            bordered: true,
            striped: false,
            glyphs: None,
            row_height: None,
            cell_padding_x: None,
            editing: None,
        }
    }

    /// `msv_body_measure`'s `Table` arm mirrors `DataTable`'s own
    /// `Primitive::measure` exactly: header, every data row, the pinned
    /// footer (`row_height * 2.0`) and the bordered frame (`+2`), not just
    /// `rows.len()` rows at one row height each.
    #[test]
    fn a_bordered_footer_table_measures_header_rows_footer_and_border() {
        let body = SectionBody::Table(bordered_footer_table());
        // Pixel: header `1.2 ×` rounded, 3 rows, footer `2 ×`, border `+2`.
        assert_eq!(
            msv_body_measure(&body, &None, 20.0).content_size,
            (20.0f32 * 1.2).round() + 3.0 * 20.0 + 20.0 * 2.0 + 2.0
        );
        // Cells: header `1 ×`, 3 rows, footer `2 ×`, border `+2`.
        assert_eq!(
            msv_body_measure(&body, &None, 1.0).content_size,
            1.0 + 3.0 + 2.0 + 2.0
        );
    }

    /// A content-sized table section, laid out through the whole-panel
    /// scroll mode a SQL client's result sections use, gets a body exactly
    /// as tall as the table itself needs for its header, every row, the
    /// footer and the border — so the table's own layout has room for
    /// every row and the footer is not clipped behind a body sized by
    /// `rows.len()` alone.
    #[cfg(any(
        feature = "gtk",
        feature = "tui",
        feature = "win",
        all(feature = "macos", target_os = "macos")
    ))]
    #[test]
    fn a_content_table_section_with_footer_and_border_reserves_every_row() {
        use crate::primitive::{LayoutCtx, Primitive};
        use crate::primitives::multi_section_view::{
            Axis, ScrollMode, SectionBodyLayout, SectionHeader, SectionSize,
        };

        let table = bordered_footer_table();
        let view = MultiSectionView {
            id: WidgetId::new("view"),
            sections: vec![Section {
                id: "results".into(),
                header: SectionHeader {
                    title: StyledText::plain("RESULTS"),
                    show_chevron: true,
                    ..Default::default()
                },
                body: SectionBody::Table(table),
                aux: None,
                size: SectionSize::Content,
                collapsed: false,
                min_size: None,
                max_size: None,
            }],
            active_section: None,
            axis: Axis::Vertical,
            allow_resize: false,
            allow_collapse: true,
            scroll_mode: ScrollMode::WholePanel,
            has_focus: false,
            panel_scroll: 0.0,
        };
        let ctx = LayoutCtx::new(20.0, 8.0, false).with_chrome_line_height(20.0);
        let layout = Primitive::layout(&view, &ctx, Rect::new(0.0, 0.0, 300.0, 600.0));
        let section = layout.section(0).expect("section laid out");
        let expected_height = (20.0f32 * 1.2).round() + 3.0 * 20.0 + 20.0 * 2.0 + 2.0;
        assert!(
            (section.body_bounds.height - expected_height).abs() < 1e-3,
            "body_bounds.height {} should hold header + rows + footer + border ({expected_height})",
            section.body_bounds.height
        );
        let body = layout.body(0).expect("body laid out");
        let SectionBodyLayout::Table(table_layout) = &body.layout else {
            panic!("table body");
        };
        assert_eq!(
            table_layout.layout.visible_rows, 3,
            "every row fits — none is clipped behind the footer"
        );
        assert!(
            table_layout.layout.footer_height > 0.0,
            "the footer is reserved, not squeezed out of a too-short body"
        );
    }
}
