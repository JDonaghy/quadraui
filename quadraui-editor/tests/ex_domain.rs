//! The ex command line over a host-defined cell domain, driven only
//! through the public `quadraui_editor::ex` API: a toy spreadsheet
//! implements `AddressSpace` + `ExDomain` with `A1`-style addresses, and
//! every test runs real command lines through `execute_domain_line`.

use quadraui_editor::ex::{execute_domain_line, AddressSpace, BuiltinSet, ExDomain, ExState};
use quadraui_text::{Effect, Pos};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cell {
    row: usize,
    col: usize,
}

fn cell(row: usize, col: usize) -> Cell {
    Cell { row, col }
}

#[derive(Default)]
struct Sheet {
    rows: Vec<Vec<String>>,
    cursor: Cell,
    visual: Option<(Cell, Cell)>,
    host_range: Option<Option<(Cell, Cell)>>,
    undo_depth: i32,
    undo_groups: usize,
}

impl Default for Cell {
    fn default() -> Self {
        cell(0, 0)
    }
}

impl Sheet {
    fn new(rows: &[&[&str]]) -> Self {
        Sheet {
            rows: rows
                .iter()
                .map(|r| r.iter().map(|s| s.to_string()).collect())
                .collect(),
            ..Sheet::default()
        }
    }

    fn cols(&self) -> usize {
        self.rows.first().map_or(0, Vec::len)
    }

    fn grid(&self) -> Vec<Vec<&str>> {
        self.rows
            .iter()
            .map(|r| r.iter().map(String::as_str).collect())
            .collect()
    }
}

impl AddressSpace for Sheet {
    type Addr = Cell;

    /// `A1`-style: one or more uppercase column letters, then a 1-based
    /// row number.
    fn parse_address<'s>(&self, input: &'s str) -> Option<(Cell, &'s str)> {
        let letters = input
            .find(|c: char| !c.is_ascii_uppercase())
            .unwrap_or(input.len());
        if letters == 0 {
            return None;
        }
        let after = &input[letters..];
        let digits = after
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(after.len());
        if digits == 0 {
            return None;
        }
        let col = input[..letters]
            .bytes()
            .fold(0usize, |acc, b| acc * 26 + (b - b'A' + 1) as usize)
            - 1;
        let row: usize = after[..digits].parse().ok()?;
        Some((cell(row.saturating_sub(1), col), &after[digits..]))
    }

    fn current(&self) -> Cell {
        self.cursor
    }

    fn last(&self) -> Cell {
        cell(
            self.rows.len().saturating_sub(1),
            self.cols().saturating_sub(1),
        )
    }

    fn row_addr(&self, row: usize) -> Cell {
        cell(row, 0)
    }

    fn mark(&self, mark: char) -> Result<Cell, String> {
        let (start, end) = self.visual.ok_or("E20: Mark not set")?;
        match mark {
            '<' => Ok(start),
            '>' => Ok(end),
            c => Err(format!("E20: Mark not set: '{c}")),
        }
    }

    fn offset(&self, addr: Cell, rows: i64) -> Cell {
        let last = self.rows.len().saturating_sub(1) as i64;
        cell(
            (addr.row as i64 + rows).clamp(0, last) as usize,
            addr.col.min(self.cols().saturating_sub(1)),
        )
    }

    fn row_of(&self, addr: &Cell) -> usize {
        addr.row
    }

    fn row_count(&self) -> usize {
        self.rows.len()
    }

    fn row_text(&self, row: usize) -> Option<String> {
        self.rows.get(row).map(|r| r.join("\t"))
    }

    fn normalize(&self, a: Cell, b: Cell) -> (Cell, Cell) {
        (
            cell(a.row.min(b.row), a.col.min(b.col)),
            cell(a.row.max(b.row), a.col.max(b.col)),
        )
    }
}

impl ExDomain for Sheet {
    fn addresses(&self, start: &Cell, end: &Cell) -> Vec<Cell> {
        (start.row..=end.row)
            .flat_map(|row| (start.col..=end.col).map(move |col| cell(row, col)))
            .collect()
    }

    fn text(&self, addr: &Cell) -> Option<String> {
        self.rows.get(addr.row)?.get(addr.col).cloned()
    }

    fn set_text(&mut self, addr: &Cell, text: String) -> Result<(), String> {
        let slot = self
            .rows
            .get_mut(addr.row)
            .and_then(|r| r.get_mut(addr.col))
            .ok_or("no such cell")?;
        *slot = text;
        Ok(())
    }

    fn delete_rows(&mut self, first: usize, last: usize) -> Result<(), String> {
        self.rows.drain(first..=last.min(self.rows.len() - 1));
        Ok(())
    }

    fn set_current(&mut self, addr: Cell) {
        self.cursor = addr;
    }

    fn jump_pos(&self, addr: &Cell) -> Pos {
        Pos::new(addr.row, addr.col)
    }

    fn host_range(&mut self, range: Option<(Cell, Cell)>) {
        self.host_range = Some(range);
    }

    fn begin_undo_group(&mut self) {
        self.undo_depth += 1;
    }

    fn end_undo_group(&mut self) {
        self.undo_depth -= 1;
        self.undo_groups += 1;
    }
}

fn sheet() -> Sheet {
    Sheet::new(&[
        &["foo", "x", "foo"],
        &["foo", "drop", "y"],
        &["z", "foo", "foo"],
        &["drop", "w", "v"],
    ])
}

#[test]
fn a_cell_range_substitutes_only_inside_its_rectangle() {
    let mut s = sheet();
    let mut state = ExState::new();
    let effects = execute_domain_line(":A1:B3s/foo/bar/", &mut s, &mut state);
    assert_eq!(effects, Vec::new());
    assert_eq!(
        s.grid(),
        vec![
            vec!["bar", "x", "foo"],
            vec!["bar", "drop", "y"],
            vec!["z", "bar", "foo"],
            vec!["drop", "w", "v"],
        ]
    );
    // The cursor lands on the last cell substituted.
    assert_eq!(s.cursor, cell(2, 1));
    assert_eq!(s.undo_depth, 0);
    assert_eq!(s.undo_groups, 1, "one command line is one undo group");
}

#[test]
fn a_backwards_cell_range_is_normalized() {
    let mut s = sheet();
    let mut state = ExState::new();
    execute_domain_line("C3:C1s/foo/bar/", &mut s, &mut state);
    assert_eq!(s.grid()[0][2], "bar");
    assert_eq!(s.grid()[2][2], "bar");
    assert_eq!(s.grid()[0][0], "foo", "column A is outside C1:C3");
}

#[test]
fn percent_substitutes_across_the_whole_sheet() {
    let mut s = sheet();
    let mut state = ExState::new();
    execute_domain_line("%s/foo/X/", &mut s, &mut state);
    assert!(s.grid().iter().flatten().all(|c| *c != "foo"));
}

#[test]
fn a_row_range_deletes_whole_rows() {
    let mut s = sheet();
    let mut state = ExState::new();
    execute_domain_line("2,3d", &mut s, &mut state);
    assert_eq!(
        s.grid(),
        vec![vec!["foo", "x", "foo"], vec!["drop", "w", "v"]]
    );
    assert_eq!(s.cursor.row, 1);
}

#[test]
fn global_deletes_every_matching_row() {
    let mut s = sheet();
    let mut state = ExState::new();
    execute_domain_line("g/drop/d", &mut s, &mut state);
    assert_eq!(
        s.grid(),
        vec![vec!["foo", "x", "foo"], vec!["z", "foo", "foo"]]
    );
    assert_eq!(state.last_pattern.as_deref(), Some("drop"));
}

#[test]
fn global_with_a_forward_deleting_subcommand_does_not_eat_an_unmatched_row() {
    // Rows: a, foo, foo, b. Matched rows are 1 and 2. Row 1's `.,+1d`
    // deletes rows 1..=2 (itself and the second match), so the second
    // match must be skipped rather than re-run on whatever row shifted
    // into its place (here, the unmatched "a"/"b" survivors).
    let mut s = Sheet::new(&[&["a"], &["foo"], &["foo"], &["b"]]);
    let mut state = ExState::new();
    execute_domain_line("g/foo/.,+1d", &mut s, &mut state);
    assert_eq!(s.grid(), vec![vec!["a"], vec!["b"]]);
}

#[test]
fn global_with_a_backward_deleting_subcommand_still_tracks_the_shift() {
    // Rows: a, foo, foo, b. Matched rows are 1 and 2. Row 1's `.,-1d`
    // deletes rows 0..=1 ("a" and the first match), leaving the second
    // match at row 0. Its own `.,-1d` then clamps to row 0 (there is no
    // row before the first), deleting just that row. Same result as
    // real vim on this buffer.
    let mut s = Sheet::new(&[&["a"], &["foo"], &["foo"], &["b"]]);
    let mut state = ExState::new();
    execute_domain_line("g/foo/.,-1d", &mut s, &mut state);
    assert_eq!(s.grid(), vec![vec!["b"]]);
}

#[test]
fn vglobal_deletes_every_non_matching_row() {
    let mut s = sheet();
    let mut state = ExState::new();
    execute_domain_line("v/drop/d", &mut s, &mut state);
    assert_eq!(
        s.grid(),
        vec![vec!["foo", "drop", "y"], vec!["drop", "w", "v"]]
    );
}

#[test]
fn a_host_verb_over_the_visual_range_surfaces_with_its_resolved_range() {
    let mut s = sheet();
    s.visual = Some((cell(1, 0), cell(2, 2)));
    let mut state = ExState::new();
    let effects = execute_domain_line(":'<,'>sort", &mut s, &mut state);
    assert_eq!(
        effects,
        vec![Effect::HostCommand("sort".to_string(), Vec::new())]
    );
    assert_eq!(s.host_range, Some(Some((cell(1, 0), cell(2, 2)))));
}

#[test]
fn a_host_verb_with_a_cell_range_and_args_surfaces_too() {
    let mut s = sheet();
    let mut state = ExState::new();
    let effects = execute_domain_line("B2:A1fmt 0.00", &mut s, &mut state);
    assert_eq!(
        effects,
        vec![Effect::HostCommand(
            "fmt".to_string(),
            vec!["0.00".to_string()]
        )]
    );
    assert_eq!(s.host_range, Some(Some((cell(0, 0), cell(1, 1)))));
}

#[test]
fn a_rangeless_host_verb_reports_no_range() {
    let mut s = sheet();
    let mut state = ExState::new();
    let effects = execute_domain_line(":w out.csv", &mut s, &mut state);
    assert_eq!(
        effects,
        vec![Effect::HostCommand(
            "w".to_string(),
            vec!["out.csv".to_string()]
        )]
    );
    assert_eq!(s.host_range, Some(None));
}

#[test]
fn an_unset_visual_mark_is_an_error_message() {
    let mut s = sheet();
    let mut state = ExState::new();
    let effects = execute_domain_line("'<,'>sort", &mut s, &mut state);
    assert!(matches!(effects.as_slice(), [Effect::Message(m)] if m.contains("E20")));
    assert_eq!(s.host_range, None, "the host verb never ran");
}

#[test]
fn a_bare_cell_address_jumps_there() {
    let mut s = sheet();
    let mut state = ExState::new();
    let effects = execute_domain_line("C3", &mut s, &mut state);
    assert_eq!(
        effects,
        vec![Effect::Jump {
            file: None,
            pos: Pos::new(2, 2)
        }]
    );
    assert_eq!(s.cursor, cell(2, 2));
}

#[test]
fn offsets_and_dot_move_by_rows_from_the_cursor() {
    let mut s = sheet();
    s.cursor = cell(0, 1);
    let mut state = ExState::new();
    execute_domain_line(".+2s/foo/Q/", &mut s, &mut state);
    assert_eq!(s.grid()[2][1], "Q");
    assert_eq!(s.grid()[2][2], "foo", "only the cursor's column");
}

#[test]
fn a_search_address_finds_the_next_matching_row() {
    let mut s = sheet();
    let mut state = ExState::new();
    execute_domain_line("/drop/d", &mut s, &mut state);
    assert_eq!(s.rows.len(), 3);
    assert_eq!(s.grid()[1], vec!["z", "foo", "foo"]);
}

#[test]
fn narrowed_builtins_hand_the_verb_to_the_host_with_its_range() {
    let mut s = sheet();
    let mut state = ExState {
        builtins: BuiltinSet::ALL.without(BuiltinSet::DELETE),
        ..ExState::new()
    };
    let effects = execute_domain_line("2,3d", &mut s, &mut state);
    assert_eq!(s.rows.len(), 4, "d must not have run");
    assert_eq!(
        effects,
        vec![Effect::HostCommand("d".to_string(), Vec::new())]
    );
    assert_eq!(s.host_range, Some(Some((cell(1, 0), cell(2, 0)))));
}

#[test]
fn text_buffer_verbs_are_host_commands_over_a_domain() {
    let mut s = sheet();
    let mut state = ExState::new();
    let effects = execute_domain_line("1m3", &mut s, &mut state);
    assert_eq!(
        effects,
        vec![Effect::HostCommand("m".to_string(), vec!["3".to_string()])]
    );
    assert_eq!(s.host_range, Some(Some((cell(0, 0), cell(0, 0)))));
}

#[test]
fn mark_has_no_domain_neutral_meaning_and_surfaces_to_the_host() {
    let mut s = sheet();
    let mut state = ExState::new();
    let effects = execute_domain_line("1mark x", &mut s, &mut state);
    assert_eq!(
        effects,
        vec![Effect::HostCommand(
            "mark".to_string(),
            vec!["x".to_string()]
        )]
    );
    assert_eq!(s.host_range, Some(Some((cell(0, 0), cell(0, 0)))));
}

#[test]
fn k_mark_surfaces_to_the_host_the_same_shape_as_mark_does() {
    let mut s = sheet();
    let mut state = ExState::new();
    let effects = execute_domain_line("1kx", &mut s, &mut state);
    assert_eq!(
        effects,
        vec![Effect::HostCommand("k".to_string(), vec!["x".to_string()])]
    );
    assert_eq!(s.host_range, Some(Some((cell(0, 0), cell(0, 0)))));
}

#[test]
fn substitute_n_flag_counts_without_editing() {
    let mut s = sheet();
    let mut state = ExState::new();
    let effects = execute_domain_line("%s/foo/bar/n", &mut s, &mut state);
    assert_eq!(
        effects,
        vec![Effect::Message("5 matches on 5 lines".to_string())]
    );
    assert_eq!(s.grid()[0][0], "foo");
}
