//! Indent-guide columns: a pure function of one line's leading
//! whitespace, not a [`super::RangeLayer`].
//!
//! A guide column is never anchored to text that could move independently
//! of the line it sits on — it only ever describes *this line's own*
//! current indentation — so there is nothing to shift or drop on an edit:
//! recomputing it fresh from the line's current text, every render, is
//! both cheaper and more obviously correct than maintaining a mark for it.

/// Column positions where an indent-guide rule should be drawn for one
/// line's text, matching `quadraui::EditorLine::indent_guides`: one guide
/// at every multiple of `indent_width` strictly inside the line's leading
/// whitespace run (a tab expands to the next `indent_width` stop). Empty
/// when `indent_width` is `0` or the line has no leading whitespace.
pub fn for_line(text: &str, indent_width: usize) -> Vec<usize> {
    if indent_width == 0 {
        return Vec::new();
    }
    let indent_cols = leading_indent_cols(text, indent_width);
    let mut guides = Vec::new();
    let mut col = indent_width;
    while col < indent_cols {
        guides.push(col);
        col += indent_width;
    }
    guides
}

/// Column width of `text`'s leading run of spaces/tabs, expanding each
/// tab to the next `tabstop` boundary.
fn leading_indent_cols(text: &str, tabstop: usize) -> usize {
    let mut col = 0;
    for ch in text.chars() {
        match ch {
            ' ' => col += 1,
            '\t' => col += tabstop - (col % tabstop),
            _ => break,
        }
    }
    col
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_indent_has_no_guides() {
        assert_eq!(for_line("fn main() {}", 4), Vec::<usize>::new());
    }

    #[test]
    fn one_indent_level_has_no_guide_yet() {
        // A guide only marks a level *inside* the indent — one level of
        // indent has nothing further in to draw a line through.
        assert_eq!(for_line("    let x = 1;", 4), Vec::<usize>::new());
    }

    #[test]
    fn two_indent_levels_draws_one_guide() {
        assert_eq!(for_line("        let x = 1;", 4), vec![4]);
    }

    #[test]
    fn three_indent_levels_draws_two_guides() {
        assert_eq!(for_line("            let x = 1;", 4), vec![4, 8]);
    }

    #[test]
    fn tabs_expand_to_the_tabstop() {
        assert_eq!(for_line("\t\tlet x = 1;", 4), vec![4]);
    }

    #[test]
    fn zero_width_disables_guides() {
        assert_eq!(for_line("            let x = 1;", 0), Vec::<usize>::new());
    }

    #[test]
    fn blank_line_has_no_guides() {
        assert_eq!(for_line("", 4), Vec::<usize>::new());
    }
}
