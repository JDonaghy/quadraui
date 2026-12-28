//! criterion benches for the per-key/per-frame cost [`View::wrap_cache`]
//! fixes: a cursor move, a single-character insert, and a frame's worth
//! of rows, each measured at 1,000 and 100,000 lines. The whole point of
//! the cache is that these pairs come out close to each other instead of
//! the 1k figure times roughly 100 — see `quadraui-editor/CHANGELOG.md`'s
//! `View::visible_rows`/`View::visible_row_count`/
//! `View::visible_rows_window`/`View::row_index_for_pos` entries for what
//! changed, and `tests/wrap_scaling_guard.rs` for the hard pass/fail
//! version of the same comparison this bench only reports.
//!
//! Run: `cargo bench -p quadraui-editor --bench wrap_scaling_bench`.

use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion};
use quadraui_editor::document::UndoKind;
use quadraui_editor::keymap::{VsCodeHostContext, VsCodeKeymap};
use quadraui_editor::view::{Editor, ViewId};
use quadraui_text::{Edit, Pos};

const LINE_COUNTS: [usize; 2] = [1_000, 100_000];
const VIEWPORT_ROWS: usize = 40;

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

/// What `EditorWidget::scroll_to_cursor` does every key: resolve the
/// primary cursor's row — never the whole document's plan.
fn resolve_cursor_row(session: &Editor, view: ViewId, cursor_line: usize) -> usize {
    let v = session.view(view).unwrap();
    let doc = session.document(v.document()).unwrap();
    v.row_index_for_pos(doc, Pos::new(cursor_line, 0))
}

/// What `EditorWidget::descriptor` does every frame: resolve the
/// cursor's row, then build the window of rows around it a render path
/// actually paints.
fn one_frame(session: &Editor, view: ViewId, cursor_line: usize) {
    let idx = resolve_cursor_row(session, view, cursor_line);
    let v = session.view(view).unwrap();
    let doc = session.document(v.document()).unwrap();
    let top = idx.saturating_sub(VIEWPORT_ROWS / 2);
    std::hint::black_box(v.visible_rows_window(doc, top, VIEWPORT_ROWS));
    std::hint::black_box(v.visible_row_count(doc));
}

fn bench_move(c: &mut Criterion) {
    let mut group = c.benchmark_group("wrap_cost_move");
    for lines in LINE_COUNTS {
        let (session, view) = make_session(lines);
        one_frame(&session, view, lines / 2); // warm the cache
        group.bench_with_input(BenchmarkId::from_parameter(lines), &lines, |b, &lines| {
            b.iter(|| resolve_cursor_row(&session, view, lines / 2));
        });
    }
    group.finish();
}

fn bench_insert(c: &mut Criterion) {
    let mut group = c.benchmark_group("wrap_cost_insert");
    for lines in LINE_COUNTS {
        group.bench_with_input(BenchmarkId::from_parameter(lines), &lines, |b, &lines| {
            let (mut session, view) = make_session(lines);
            let doc_id = session.view(view).unwrap().document();
            one_frame(&session, view, lines / 2);
            b.iter(|| {
                session
                    .edit_document(doc_id, None, |doc| {
                        doc.apply(Edit::insert(Pos::new(lines / 2, 0), "x"))
                            .unwrap();
                    })
                    .unwrap();
                one_frame(&session, view, lines / 2);
            });
        });
    }
    group.finish();
}

fn bench_frame(c: &mut Criterion) {
    let mut group = c.benchmark_group("wrap_cost_frame");
    for lines in LINE_COUNTS {
        let (session, view) = make_session(lines);
        one_frame(&session, view, 0); // warm the cache
        group.bench_with_input(BenchmarkId::from_parameter(lines), &lines, |b, &lines| {
            b.iter(|| one_frame(&session, view, lines / 2));
        });
    }
    group.finish();
}

criterion_group!(wrap_scaling, bench_move, bench_insert, bench_frame);
criterion_main!(wrap_scaling);
