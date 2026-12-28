//! Hard pass/fail guard (#3897) that a cursor move, a single-character
//! insert, and a frame's worth of rows each cost about the same at
//! 100,000 lines as at 1,000 — not the ~100x-and-up blowup the whole
//! document's row plan being rebuilt (or even just cloned) on every call
//! used to cost before `View::wrap_cache` and `View::visible_rows_window`/
//! `View::row_index_for_pos` existed. Run as part of this crate's own
//! `cargo test` (no special invocation needed); `benches/
//! wrap_scaling_bench.rs` is the criterion version of the same three
//! measurements for a human to actually profile, not a gate.
//!
//! Thresholds are deliberately generous — a debug build on a loaded CI
//! runner, not a tight release-mode number — because the only thing this
//! guard exists to catch is an *asymptotic* regression (something going
//! back to O(line count) per call), not day-to-day constant-factor noise.
//! A real regression of that shape reproduces as 50x-100x+ in practice
//! (see this file's own history before the fix), nowhere near the
//! `RATIO_BOUND`/`ABSOLUTE_MS_BOUND` margin below.

use quadraui_editor::document::UndoKind;
use quadraui_editor::keymap::{VsCodeHostContext, VsCodeKeymap};
use quadraui_editor::view::{Editor, ViewId};
use quadraui_text::{Edit, Pos};
use std::time::{Duration, Instant};

const VIEWPORT_ROWS: usize = 40;
const SMALL: usize = 1_000;
const LARGE: usize = 100_000;
const ITERS: usize = 200;

/// Absolute ceiling per call, however big the document — generous enough
/// to absorb a slow/loaded CI runner in a debug build; nowhere near what
/// an O(line count) regression at 100,000 lines would actually cost.
const ABSOLUTE_MS_BOUND: f64 = 20.0;
/// How much larger the 100,000-line cost may be than the 1,000-line
/// cost. `MIN_FLOOR_MS` keeps this meaningful when the small-document
/// cost is itself near zero (sub-microsecond timings are measurement
/// noise, not a real baseline to multiply).
const RATIO_BOUND: f64 = 10.0;
const MIN_FLOOR_MS: f64 = 0.25;

fn make_session(lines: usize) -> (Editor, ViewId) {
    let mut text = String::with_capacity(lines * 24);
    for i in 0..lines {
        text.push_str(&format!("line number {i} of some sample text\n"));
    }
    let mut session = Editor::new();
    let doc = session.open_document(&text, UndoKind::Linear);
    let view = session.new_view(
        doc,
        Box::new(VsCodeKeymap::new(VsCodeHostContext::default())),
    );
    session
        .view_mut(view)
        .unwrap()
        .set_viewport_size(VIEWPORT_ROWS, 100);
    (session, view)
}

fn resolve_cursor_row(session: &Editor, view: ViewId, cursor_line: usize) -> usize {
    let v = session.view(view).unwrap();
    let doc = session.document(v.document()).unwrap();
    v.row_index_for_pos(doc, Pos::new(cursor_line, 0))
}

fn one_frame(session: &Editor, view: ViewId, cursor_line: usize) {
    let idx = resolve_cursor_row(session, view, cursor_line);
    let v = session.view(view).unwrap();
    let doc = session.document(v.document()).unwrap();
    let top = idx.saturating_sub(VIEWPORT_ROWS / 2);
    std::hint::black_box(v.visible_rows_window(doc, top, VIEWPORT_ROWS));
    std::hint::black_box(v.visible_row_count(doc));
}

fn ms_per_iter(iters: usize, mut f: impl FnMut()) -> f64 {
    for _ in 0..iters / 10 {
        f(); // warm up (fills caches/allocators) before the timed loop
    }
    let start = Instant::now();
    for _ in 0..iters {
        f();
    }
    duration_ms(start.elapsed()) / iters as f64
}

fn duration_ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn assert_flat(label: &str, small_ms: f64, large_ms: f64) {
    assert!(
        small_ms < ABSOLUTE_MS_BOUND,
        "{label} at {SMALL} lines cost {small_ms:.4}ms, over the {ABSOLUTE_MS_BOUND}ms ceiling"
    );
    assert!(
        large_ms < ABSOLUTE_MS_BOUND,
        "{label} at {LARGE} lines cost {large_ms:.4}ms, over the {ABSOLUTE_MS_BOUND}ms ceiling \
         -- its cost has started growing with the document's line count again"
    );
    let bound = (small_ms * RATIO_BOUND).max(MIN_FLOOR_MS);
    assert!(
        large_ms <= bound,
        "{label} cost {large_ms:.4}ms at {LARGE} lines but only {small_ms:.4}ms at {SMALL} -- \
         that's {:.1}x, over the {RATIO_BOUND}x bound: its cost is growing with the document's \
         line count again, not staying flat per visible row",
        large_ms / small_ms.max(f64::MIN_POSITIVE)
    );
}

#[test]
fn cursor_move_cost_does_not_grow_with_document_size() {
    let (small_session, small_view) = make_session(SMALL);
    let (large_session, large_view) = make_session(LARGE);
    let small_ms = ms_per_iter(ITERS, || {
        resolve_cursor_row(&small_session, small_view, SMALL / 2);
    });
    let large_ms = ms_per_iter(ITERS, || {
        resolve_cursor_row(&large_session, large_view, LARGE / 2);
    });
    assert_flat("cursor move", small_ms, large_ms);
}

#[test]
fn frame_build_cost_does_not_grow_with_document_size() {
    let (small_session, small_view) = make_session(SMALL);
    let (large_session, large_view) = make_session(LARGE);
    let small_ms = ms_per_iter(ITERS, || one_frame(&small_session, small_view, SMALL / 2));
    let large_ms = ms_per_iter(ITERS, || one_frame(&large_session, large_view, LARGE / 2));
    assert_flat("frame build", small_ms, large_ms);
}

#[test]
fn insert_cost_does_not_grow_with_document_size() {
    let (mut small_session, small_view) = make_session(SMALL);
    let (mut large_session, large_view) = make_session(LARGE);
    let small_doc = small_session.view(small_view).unwrap().document();
    let large_doc = large_session.view(large_view).unwrap().document();
    // Warm each cache once before timing so the first `apply` (a cache
    // miss, same for either size) isn't what gets measured.
    one_frame(&small_session, small_view, SMALL / 2);
    one_frame(&large_session, large_view, LARGE / 2);

    let small_ms = ms_per_iter(ITERS, || {
        small_session
            .edit_document(small_doc, None, |doc| {
                doc.apply(Edit::insert(Pos::new(SMALL / 2, 0), "x"))
                    .unwrap();
            })
            .unwrap();
        one_frame(&small_session, small_view, SMALL / 2);
    });
    let large_ms = ms_per_iter(ITERS, || {
        large_session
            .edit_document(large_doc, None, |doc| {
                doc.apply(Edit::insert(Pos::new(LARGE / 2, 0), "x"))
                    .unwrap();
            })
            .unwrap();
        one_frame(&large_session, large_view, LARGE / 2);
    });
    assert_flat("insert", small_ms, large_ms);
}

/// A single multi-megabyte line (no newlines at all) with no horizontal
/// wrap must stay cheap per key too — the `A 2 MB single line stays
/// usable` acceptance case, where a line's own length, not the document's
/// line count, is what used to dominate (`Document::line`/`chars().count()`
/// over the whole line, on every edit's `clamp_views_to_document` *and*
/// every `visible_rows` call).
#[test]
fn a_multi_megabyte_single_line_stays_well_under_the_per_key_budget() {
    const PER_KEY_BOUND_MS: f64 = 5.0;
    let mut session = Editor::new();
    let doc_id = session.open_document(&"x".repeat(2_000_000), UndoKind::Linear);
    let view = session.new_view(
        doc_id,
        Box::new(VsCodeKeymap::new(VsCodeHostContext::default())),
    );
    session
        .view_mut(view)
        .unwrap()
        .set_viewport_size(VIEWPORT_ROWS, 100);
    one_frame(&session, view, 0);

    let ms = ms_per_iter(50, || {
        session
            .edit_document(doc_id, None, |doc| {
                doc.apply(Edit::insert(Pos::new(0, 0), "y")).unwrap();
            })
            .unwrap();
        one_frame(&session, view, 0);
    });
    assert!(
        ms < PER_KEY_BOUND_MS,
        "a key on a 2MB single line cost {ms:.4}ms, over the {PER_KEY_BOUND_MS}ms budget"
    );
}
