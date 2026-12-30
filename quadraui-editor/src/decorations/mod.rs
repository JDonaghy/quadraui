//! Host-owned decoration layers anchored to a [`crate::Document`].
//!
//! A decoration layer is a [`RangeLayer`] of some per-decoration payload
//! (a diagnostic message, a git gutter sign, …), each entry keyed by the
//! [`quadraui_text::Range`] it paints over. Every layer shifts with the
//! document's edits exactly like an L2 [`crate::document::marks::MarkSet`]
//! — in fact it reuses the same position math
//! (`crate::document::marks::shift_pos_for_edit`) — with one addition a
//! plain mark doesn't have: a decoration whose own range is wholly
//! consumed by a delete is dropped outright rather than collapsing to a
//! zero-width point. A diagnostic squiggle under text that no longer
//! exists has nothing left to annotate; a mark used as a gap buffer
//! (a fold boundary, a tree-sitter injection point) still wants to
//! survive at that point.
//!
//! [`Decorations`] bundles one [`RangeLayer`] per kind a host typically
//! needs — diagnostics, gutter signs (git), spell errors, ghost/inline
//! text, semantic tokens and blame, plus search matches — each
//! independently replaceable: a host that has no spell checker simply
//! never inserts into `spell_errors`, and nothing downstream cares.
//! Indent guides and bracket match are *not* layers here: both are pure
//! functions of the buffer's current text ([`indent_guides::for_line`],
//! [`bracket_match::find_match`]), cheap enough to recompute every frame,
//! so there is nothing to anchor or shift.
//!
//! A host painting through `quadraui`'s `Editor`/`EditorLine` widget
//! primitive turns a `Decorations` (plus the two pure-function layers)
//! into that primitive's fields itself, in whatever z-order it wants —
//! this crate has no such adapter of its own since it carries no
//! dependency on `quadraui` to build an `EditorLine` with.

pub mod bracket_match;
pub mod indent_guides;

use crate::document::marks::shift_pos_for_edit;
use quadraui_text::{Edit, Range};
use std::collections::HashMap;

/// LSP diagnostic severity, this crate's own copy of the same 1–4 LSP
/// wire scale as `quadraui::DiagnosticSeverity` — kept local rather than
/// shared so this crate carries no dependency on a widget library for an
/// enum this small. `Ord` makes "the worst severity on a line" a plain
/// `min` over its diagnostics, matching LSP's convention that a lower
/// number is worse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DiagnosticSeverity {
    Error = 1,
    Warning = 2,
    Information = 3,
    Hint = 4,
}

impl DiagnosticSeverity {
    /// Every severity, worst first.
    pub const ALL: [DiagnosticSeverity; 4] = [
        DiagnosticSeverity::Error,
        DiagnosticSeverity::Warning,
        DiagnosticSeverity::Information,
        DiagnosticSeverity::Hint,
    ];

    /// `self`'s lowercase name — `"error"`, `"warning"`, `"information"`
    /// or `"hint"` — the string form a binding puts on the wire.
    pub fn name(self) -> &'static str {
        match self {
            DiagnosticSeverity::Error => "error",
            DiagnosticSeverity::Warning => "warning",
            DiagnosticSeverity::Information => "information",
            DiagnosticSeverity::Hint => "hint",
        }
    }

    /// The severity [`Self::name`] returns `name` for, or `None` when
    /// `name` is none of the four.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }
}

/// Per-line git diff status, this crate's own copy of the same shape as
/// `quadraui::GitLineStatus`, for the same reason as [`DiagnosticSeverity`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GitLineStatus {
    Added,
    Modified,
    /// Lines were deleted at this position.
    Deleted,
}

/// Per-span style for a [`SemanticToken`], this crate's own copy of the
/// same fields as `quadraui::EditorStyle`, for the same reason as
/// [`DiagnosticSeverity`]. Colours are plain `(r, g, b, a)` tuples rather
/// than a dedicated colour type — this crate has no other use for one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DecorationStyle {
    pub fg: (u8, u8, u8, u8),
    pub bg: Option<(u8, u8, u8, u8)>,
    pub bold: bool,
    pub italic: bool,
    pub font_scale: f32,
}

/// Opaque id for one entry in a [`RangeLayer`], unique within the layer
/// that minted it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DecorationId(u64);

impl DecorationId {
    /// `self`'s raw id, for a host that must hand it across an FFI/wire
    /// boundary (a binding's own `u64`/`number`) instead of this opaque
    /// type — see [`Self::from_raw`] for the inverse.
    pub fn into_raw(self) -> u64 {
        self.0
    }

    /// The counterpart of [`Self::into_raw`]: reconstructs the id a
    /// previous [`RangeLayer::insert`] minted, for a later
    /// [`RangeLayer::remove`]/[`RangeLayer::get`] call.
    pub fn from_raw(raw: u64) -> Self {
        DecorationId(raw)
    }
}

/// One decoration layer: a host-owned set of `(Range, T)` entries anchored
/// to a [`crate::Document`]'s buffer.
///
/// Shifts with [`Self::notify_edit`], the same call a host makes on a
/// [`crate::document::marks::MarkSet`] after every [`crate::Document::apply`]
/// (or drains via [`crate::Document::take_pending_edits`]). Unlike a plain
/// mark, an entry whose range is non-empty and gets wholly deleted by an
/// edit is removed from the layer rather than collapsed to a point — see
/// the module doc for why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RangeLayer<T> {
    entries: HashMap<DecorationId, (Range, T)>,
    next_id: u64,
}

impl<T> Default for RangeLayer<T> {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            next_id: 0,
        }
    }
}

impl<T> RangeLayer<T> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds an entry over `range`, returning the id a later
    /// [`Self::remove`] uses to take it back out.
    pub fn insert(&mut self, range: Range, data: T) -> DecorationId {
        let id = DecorationId(self.next_id);
        self.next_id += 1;
        self.entries.insert(id, (range, data));
        id
    }

    pub fn remove(&mut self, id: DecorationId) -> Option<(Range, T)> {
        self.entries.remove(&id)
    }

    pub fn get(&self, id: DecorationId) -> Option<(&Range, &T)> {
        self.entries.get(&id).map(|(r, t)| (r, t))
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (DecorationId, &Range, &T)> {
        self.entries.iter().map(|(id, (r, t))| (*id, r, t))
    }

    /// Every entry touching buffer line `line_idx` — a range whose
    /// `start.line..=end.line` includes it — with the column span clipped
    /// to this line: `0` when the range started on an earlier line, and
    /// `None` (meaning "to end of line") when it continues past this one.
    pub fn on_line(
        &self,
        line_idx: usize,
    ) -> impl Iterator<Item = (DecorationId, usize, Option<usize>, &T)> {
        self.entries.iter().filter_map(move |(id, (r, t))| {
            if line_idx < r.start.line || line_idx > r.end.line {
                return None;
            }
            let start_col = if r.start.line == line_idx {
                r.start.col
            } else {
                0
            };
            let end_col = if r.end.line == line_idx {
                Some(r.end.col)
            } else {
                None
            };
            Some((*id, start_col, end_col, t))
        })
    }

    /// Shifts (or drops, per the module doc) every entry for `edit`, the
    /// same [`Edit`] just applied to the document this layer anchors to.
    pub fn notify_edit(&mut self, edit: &Edit) {
        if let Edit::Delete { range: del } = edit {
            if del.start < del.end {
                self.entries.retain(|_, (range, _)| {
                    !(range.start < range.end && del.start <= range.start && range.end <= del.end)
                });
            }
        }
        for (range, _) in self.entries.values_mut() {
            range.start = shift_pos_for_edit(range.start, edit);
            range.end = shift_pos_for_edit(range.end, edit);
        }
    }
}

/// One LSP-style diagnostic, the payload of [`Decorations::diagnostics`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: DiagnosticSeverity,
    pub message: String,
}

/// One gutter sign, the payload of [`Decorations::gutter_signs`]. Uses
/// this crate's own [`GitLineStatus`] rather than minting a parallel enum
/// — a gutter sign *is* a git line status today; a future non-git sign
/// kind grows this type, not a sibling one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GutterSign {
    pub status: GitLineStatus,
}

/// One semantic-highlight span, the payload of [`Decorations::semantic_tokens`].
/// Carries the full [`DecorationStyle`] (fg/bg/bold/italic) an LSP semantic
/// token or any other higher-fidelity highlighter wants to paint — a host
/// merges it over the buffer's tree-sitter spans at its own paint
/// boundary.
#[derive(Debug, Clone, PartialEq)]
pub struct SemanticToken {
    pub style: DecorationStyle,
}

/// Every decoration layer a host may push onto one [`crate::Document`].
///
/// Independently replaceable: a host populates only the layers it has
/// data for (never spell-checking leaves `spell_errors` permanently
/// empty) and nothing else notices. `ghost_text`, `blame` and
/// `search_matches` carry no payload type here because the string/flag
/// they need *is* the only thing the layer records — [`render`] reads it
/// straight off the layer's `Range`/`String`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Decorations {
    pub diagnostics: RangeLayer<Diagnostic>,
    pub gutter_signs: RangeLayer<GutterSign>,
    pub spell_errors: RangeLayer<()>,
    pub ghost_text: RangeLayer<String>,
    pub semantic_tokens: RangeLayer<SemanticToken>,
    pub blame: RangeLayer<String>,
    pub search_matches: RangeLayer<()>,
}

impl Decorations {
    pub fn new() -> Self {
        Self::default()
    }

    /// Shifts (or drops) every layer's entries for `edit` — call once per
    /// [`Edit`] a host takes off [`crate::Document::take_pending_edits`],
    /// the same pattern `crate::view::Editor` uses to keep marks in sync.
    pub fn notify_edit(&mut self, edit: &Edit) {
        self.diagnostics.notify_edit(edit);
        self.gutter_signs.notify_edit(edit);
        self.spell_errors.notify_edit(edit);
        self.ghost_text.notify_edit(edit);
        self.semantic_tokens.notify_edit(edit);
        self.blame.notify_edit(edit);
        self.search_matches.notify_edit(edit);
    }

    /// Convenience for a batch of edits (e.g. a whole `take_pending_edits()`
    /// drain), applied in order.
    pub fn notify_edits(&mut self, edits: &[Edit]) {
        for edit in edits {
            self.notify_edit(edit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quadraui_text::Pos;

    fn range(a: (usize, usize), b: (usize, usize)) -> Range {
        Range::new(Pos::new(a.0, a.1), Pos::new(b.0, b.1))
    }

    /// [`DecorationId::into_raw`]/[`DecorationId::from_raw`] round-trip a
    /// [`RangeLayer::insert`]ed id through the plain `u64` a binding puts
    /// on the wire, and the reconstructed id still finds the same entry.
    #[test]
    fn decoration_id_round_trips_through_its_raw_u64() {
        let mut layer = RangeLayer::new();
        let id = layer.insert(range((0, 0), (0, 1)), "payload".to_string());
        let raw = id.into_raw();
        let rebuilt = DecorationId::from_raw(raw);
        assert_eq!(rebuilt, id);
        assert_eq!(layer.get(rebuilt).unwrap().1, "payload");
    }

    #[test]
    fn diagnostic_severity_names_round_trip_and_reject_unknowns() {
        for severity in DiagnosticSeverity::ALL {
            assert_eq!(
                DiagnosticSeverity::from_name(severity.name()),
                Some(severity)
            );
        }
        assert_eq!(DiagnosticSeverity::from_name("Error"), None);
        assert_eq!(DiagnosticSeverity::from_name("catastrophic"), None);
    }

    #[test]
    fn insert_before_a_decoration_shifts_it_right() {
        let mut layer = RangeLayer::new();
        let id = layer.insert(range((0, 5), (0, 8)), ());
        layer.notify_edit(&Edit::insert(Pos::new(0, 0), "ab"));
        assert_eq!(layer.get(id).unwrap().0, &range((0, 7), (0, 10)));
    }

    #[test]
    fn insert_above_a_decoration_shifts_it_down() {
        let mut layer = RangeLayer::new();
        let id = layer.insert(range((2, 0), (2, 3)), ());
        layer.notify_edit(&Edit::insert(Pos::new(0, 0), "a\nb\n"));
        assert_eq!(layer.get(id).unwrap().0, &range((4, 0), (4, 3)));
    }

    #[test]
    fn delete_below_a_decoration_leaves_it_untouched() {
        let mut layer = RangeLayer::new();
        let id = layer.insert(range((0, 1), (0, 3)), ());
        layer.notify_edit(&Edit::delete(range((0, 5), (0, 8))));
        assert_eq!(layer.get(id).unwrap().0, &range((0, 1), (0, 3)));
    }

    #[test]
    fn deleting_a_decoration_wholesale_drops_it() {
        let mut layer = RangeLayer::new();
        let id = layer.insert(
            range((0, 2), (0, 5)),
            Diagnostic {
                severity: DiagnosticSeverity::Error,
                message: "oops".into(),
            },
        );
        layer.notify_edit(&Edit::delete(range((0, 2), (0, 5))));
        assert!(layer.get(id).is_none());
        assert!(layer.is_empty());
    }

    #[test]
    fn deleting_a_superset_range_drops_the_decoration_inside_it() {
        let mut layer = RangeLayer::new();
        let id = layer.insert(range((0, 2), (0, 5)), ());
        layer.notify_edit(&Edit::delete(range((0, 0), (0, 10))));
        assert!(layer.get(id).is_none());
    }

    #[test]
    fn a_partial_delete_shifts_rather_than_drops() {
        let mut layer = RangeLayer::new();
        let id = layer.insert(range((0, 2), (0, 8)), ());
        // Deletes only the first half of the decoration's range.
        layer.notify_edit(&Edit::delete(range((0, 0), (0, 4))));
        assert_eq!(layer.get(id).unwrap().0, &range((0, 0), (0, 4)));
    }

    #[test]
    fn a_zero_width_point_survives_a_delete_around_it() {
        // Ghost text is anchored to a point, not a span; deleting text
        // around it just shifts it, never drops it.
        let mut layer = RangeLayer::new();
        let id = layer.insert(Range::at(Pos::new(0, 5)), "ghost".to_string());
        layer.notify_edit(&Edit::delete(range((0, 0), (0, 3))));
        assert_eq!(layer.get(id).unwrap().0, &Range::at(Pos::new(0, 2)));
    }

    #[test]
    fn a_whole_line_sign_is_dropped_when_its_own_line_is_deleted() {
        // A gutter sign (or blame line) anchors to the full-line range
        // `(line_idx, 0)..(line_idx + 1, 0)`, not a zero-width point, so
        // that deleting exactly that line drops the sign instead of
        // relocating it onto whatever line slides up to take its place.
        let mut layer = RangeLayer::new();
        let id = layer.insert(
            range((3, 0), (4, 0)),
            GutterSign {
                status: GitLineStatus::Modified,
            },
        );
        layer.notify_edit(&Edit::delete(range((3, 0), (4, 0))));
        assert!(layer.get(id).is_none());
        assert!(layer.is_empty());
    }

    #[test]
    fn a_whole_line_sign_is_dropped_when_deleted_by_a_wider_multiline_edit() {
        let mut layer = RangeLayer::new();
        let id = layer.insert(
            range((3, 0), (4, 0)),
            GutterSign {
                status: GitLineStatus::Modified,
            },
        );
        // Deletes lines 2-3 together; the sign on line 3 must still be
        // dropped, not collapsed onto line 2.
        layer.notify_edit(&Edit::delete(range((2, 0), (4, 0))));
        assert!(layer.get(id).is_none());
        assert!(layer.is_empty());
    }

    #[test]
    fn edits_on_other_layers_are_untouched_by_notify_edit() {
        let mut decorations = Decorations::new();
        let diag = decorations.diagnostics.insert(
            range((3, 0), (3, 4)),
            Diagnostic {
                severity: DiagnosticSeverity::Warning,
                message: "unused".into(),
            },
        );
        let sign = decorations.gutter_signs.insert(
            range((3, 0), (4, 0)),
            GutterSign {
                status: GitLineStatus::Modified,
            },
        );
        decorations.notify_edit(&Edit::insert(Pos::new(0, 0), "x\n"));
        assert_eq!(
            decorations.diagnostics.get(diag).unwrap().0,
            &range((4, 0), (4, 4))
        );
        assert_eq!(
            decorations.gutter_signs.get(sign).unwrap().0,
            &range((4, 0), (5, 0))
        );
    }

    #[test]
    fn on_line_clips_a_multiline_range_to_the_queried_line() {
        let mut layer = RangeLayer::new();
        layer.insert(range((1, 3), (3, 2)), ());
        let hits: Vec<_> = layer.on_line(2).collect();
        assert_eq!(hits.len(), 1);
        let (_, start, end, _) = hits[0];
        assert_eq!(start, 0);
        assert_eq!(end, None);

        let hits: Vec<_> = layer.on_line(1).collect();
        let (_, start, end, _) = hits[0];
        assert_eq!(start, 3);
        assert_eq!(end, None);

        let hits: Vec<_> = layer.on_line(3).collect();
        let (_, start, end, _) = hits[0];
        assert_eq!(start, 0);
        assert_eq!(end, Some(2));

        assert!(layer.on_line(0).next().is_none());
        assert!(layer.on_line(4).next().is_none());
    }
}
