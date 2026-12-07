//! Writing cells into a sheet's file, keeping everything else exactly as it
//! was written.

use std::collections::{BTreeMap, HashMap};

use crate::csv::{self, Field};
use crate::formula::CellRef;

/// The text with each cell in `cells` replaced by its new text, already
/// written as a CSV field. `rows` is the text read with [`csv::parse`]. A
/// cell past the end of its row gets commas before it, but its row must be
/// in the sheet.
pub fn cells(text: &str, rows: &[Vec<Field>], cells: &HashMap<CellRef, String>) -> String {
    let body = csv::without_bom(text);
    let mut by_row: BTreeMap<usize, BTreeMap<usize, &str>> = BTreeMap::new();
    for (cell, written) in cells {
        by_row
            .entry(cell.row)
            .or_default()
            .insert(cell.col, written);
    }
    let mut edits = Vec::new();
    for (row, written) in by_row {
        let fields = &rows[row];
        let mut last = fields.len() - 1;
        let mut added = String::new();
        for (&col, text) in &written {
            if col > last {
                added.push_str(&",".repeat(col - last));
                added.push_str(text);
                last = col;
            }
        }
        // Before the cells that are already there, so that if the last of
        // them is blank, what's added still goes after it.
        let end = fields[fields.len() - 1].end;
        edits.push((end..end, added));
        for (col, text) in written {
            if let Some(field) = fields.get(col) {
                edits.push((field.start..field.end, text.to_string()));
            }
        }
    }
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut out: Vec<char> = body.chars().collect();
    for (range, text) in edits {
        out.splice(range, text.chars());
    }
    let bom = &text[..text.len() - body.len()];
    bom.chars().chain(out).collect()
}

/// A formula as a CSV field: in quotes if `quoted`, as when the cell it
/// was copied from was, or if it wouldn't read back the same without them.
pub fn formula(formula: &str, quoted: bool) -> String {
    let plain = Field {
        text: formula.to_string(),
        end: formula.chars().count(),
        ..Field::default()
    };
    if !quoted && csv::parse(formula) == [vec![plain]] {
        formula.to_string()
    } else {
        quote(formula)
    }
}

/// What someone typed for a cell, as a CSV field. It's kept as typed if it
/// reads back as one cell, so `"3"` stays a label and `"£1,234.56"` stays
/// in quotes; otherwise it's put in quotes, so `Compost, 2 tonnes` is one
/// cell.
pub fn typed(value: &str) -> String {
    let fields = csv::parse(value);
    let one_cell = !value.contains(['\n', '\r'])
        && fields.len() == 1
        && fields[0].len() == 1
        && fields[0][0].problem.is_none();
    if one_cell || value.is_empty() {
        value.to_string()
    } else {
        quote(value)
    }
}

fn quote(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_cells_stay_as_typed_unless_they_need_quotes() {
        for kept in [
            "£53.50",
            "-£5",
            "\"3\"",
            "\"£1,234.56\"",
            "6\" pots",
            "=SUM(A1,A2)",
            "",
        ] {
            assert_eq!(typed(kept), kept);
        }
        assert_eq!(typed("Compost, 2 tonnes"), "\"Compost, 2 tonnes\"");
        assert_eq!(typed("\"oops"), "\"\"\"oops\"");
        assert_eq!(typed("two\nlines"), "\"two\nlines\"");
    }

    #[test]
    fn writes_cells_in_place_and_past_the_end_of_a_row() {
        let text = "\u{feff}a,b,c\r\nd\r\n,\"x, y\",\r\n";
        let rows = csv::parse(text);
        let mut new = HashMap::new();
        new.insert(CellRef { col: 1, row: 0 }, "B".to_string());
        new.insert(CellRef { col: 3, row: 1 }, "D".to_string());
        new.insert(CellRef { col: 1, row: 2 }, "z".to_string());
        new.insert(CellRef { col: 2, row: 2 }, "w".to_string());
        assert_eq!(
            cells(text, &rows, &new),
            "\u{feff}a,B,c\r\nd,,,D\r\n,z,w\r\n"
        );
    }
}
