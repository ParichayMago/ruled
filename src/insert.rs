//! Adding a blank row to a sheet's file, with the formulas changed to
//! follow the cells they used. The rest of the file is kept exactly as it
//! was written: only the new line and the row numbers that moved change.

use std::ops::Range;

use crate::csv;
use crate::formula::{self, CellRef, Reference, Written};

pub struct Inserted {
    /// The whole file with the new row in it.
    pub text: String,
    /// How many formulas were changed.
    pub changed: usize,
    /// Formulas that may need a look, such as a total that stops just
    /// above the new row and so doesn't include it, and lines whose formulas
    /// couldn't be changed.
    pub notes: Vec<String>,
}

/// Puts a blank row in at `at`, counted from zero, so the row that was there
/// and every row below it move down one. References to those rows move with
/// them, so a range across the new row, such as a total, grows to cover it.
pub fn insert_row(text: &str, at: usize) -> Result<Inserted, String> {
    let body = csv::without_bom(text);
    let chars: Vec<char> = body.chars().collect();
    let rows = csv::parse(text);
    if at > rows.len() {
        return Err(format!(
            "row {} is past the end of the sheet, which has {}; the new row can be 1 to {}",
            at + 1,
            plural(rows.len(), "row", "rows"),
            rows.len() + 1
        ));
    }
    let line_break = if body.contains("\r\n") { "\r\n" } else { "\n" };
    let moved = |row: usize| if row >= at { row + 1 } else { row };

    // Changes to make, as character positions in `chars` and new text.
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let mut changed = 0;
    let mut notes = Vec::new();
    for (r, fields) in rows.iter().enumerate() {
        for (c, field) in fields.iter().enumerate() {
            let cell = CellRef {
                col: c,
                row: moved(r),
            };
            if field.problem.is_some() {
                if field.text.contains('=') {
                    notes.push(format!(
                        "{cell}: a quote here doesn't close, so formulas in the rest of row {} \
                         weren't changed",
                        cell.row + 1
                    ));
                }
                continue;
            }
            let Some(src) = field.text.trim().strip_prefix('=') else {
                continue;
            };
            // Where the formula after `=` starts in the field's text.
            let offset = field.text.chars().take_while(|ch| *ch != '=').count() + 1;
            let mut renumbered = Vec::new();
            let mut renumber = |w: &Written| {
                if w.cell.row >= at {
                    let digits = w.row_digits.start + offset..w.row_digits.end + offset;
                    renumbered.push((digits, (w.cell.row + 2).to_string()));
                }
            };
            let refs = formula::references(src);
            for reference in &refs {
                match reference {
                    Reference::Cell(w) => renumber(w),
                    Reference::Range(a, b) => {
                        renumber(a);
                        renumber(b);
                    }
                }
            }
            let mut new_text: Vec<char> = field.text.chars().collect();
            if !renumbered.is_empty() {
                changed += 1;
                let positions = csv::positions(&chars, field);
                for (digits, number) in renumbered.iter().rev() {
                    let raw = positions[digits.start]..positions[digits.end - 1] + 1;
                    edits.push((raw, number.clone()));
                    new_text.splice(digits.clone(), number.chars());
                }
            }
            let new_text: String = new_text.into_iter().collect();
            notes.extend(notes_for(new_text.trim(), cell, r, at, &refs));
        }
    }

    match rows.get(at) {
        Some(row) => {
            let start = row.first().map_or(chars.len(), |f| f.start);
            edits.push((start..start, line_break.to_string()));
        }
        None => {
            let ends_line = chars.is_empty() || chars.last() == Some(&'\n');
            let added = if ends_line {
                line_break.to_string()
            } else {
                line_break.repeat(2)
            };
            edits.push((chars.len()..chars.len(), added));
        }
    }

    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut out = chars;
    for (range, new) in edits {
        out.splice(range, new.chars());
    }
    let bom = &text[..text.len() - body.len()];
    Ok(Inserted {
        text: bom.chars().chain(out).collect(),
        changed,
        notes,
    })
}

/// Notes on a changed formula, now `formula` in `cell`, that was in row
/// `was` before the new row went in at `at`.
fn notes_for(
    formula: &str,
    cell: CellRef,
    was: usize,
    at: usize,
    refs: &[Reference],
) -> Vec<String> {
    let new_row = at + 1;
    let mut notes = Vec::new();
    for reference in refs {
        match reference {
            Reference::Range(a, b) => {
                let (first, last) = (a.cell.row.min(b.cell.row), a.cell.row.max(b.cell.row));
                // A running total that ends on its own row is left alone.
                if last + 1 == at && was != last {
                    notes.push(format!(
                        "{cell}: {formula} stops just above the new row {new_row}, so it doesn't include it"
                    ));
                } else if first == at {
                    notes.push(format!(
                        "{cell}: {formula} starts just below the new row {new_row}, so it doesn't include it"
                    ));
                }
            }
            // Such as a running balance, which now skips the new row.
            Reference::Cell(w) if was == at && w.cell.row + 1 == at => {
                notes.push(format!(
                    "{cell}: {formula} still uses {}, from above the new row {new_row}",
                    w.cell
                ));
            }
            Reference::Cell(_) => {}
        }
    }
    notes
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

#[cfg(test)]
mod tests {
    use super::insert_row;
    use crate::sheet::{Sheet, Value};

    const ALLOTMENT: &str = include_str!("../examples/allotment.csv");

    fn insert(text: &str, row: usize) -> String {
        insert_row(text, row - 1).unwrap().text
    }

    /// Every cell of the sheet works out the same after the new row goes
    /// in, just one row lower if it was at or below it, and the new row is
    /// blank.
    fn assert_same_values(before: &str, row: usize) {
        let after = insert(before, row);
        let old = Sheet::from_csv(before).evaluate_on(0);
        let new = Sheet::from_csv(&after).evaluate_on(0);
        assert_eq!(new.len(), old.len() + 1, "{after}");
        for (r, values) in old.iter().enumerate() {
            let moved = if r + 1 >= row { r + 1 } else { r };
            assert_eq!(&new[moved], values, "row {} of {after}", r + 1);
        }
        assert!(new[row - 1].iter().all(|v| *v == Value::Empty), "{after}");
    }

    #[test]
    fn every_formula_keeps_its_value_wherever_the_row_goes() {
        let rows = ALLOTMENT.lines().count();
        for row in 1..=rows + 1 {
            assert_same_values(ALLOTMENT, row);
            assert_same_values(&ALLOTMENT.replace('\n', "\r\n"), row);
            assert_same_values(ALLOTMENT.trim_end(), row);
        }
    }

    #[test]
    fn splitting_a_plot_grows_the_totals() {
        let rents = "Plot,Rent,Paid,Due\n\
                     \"1\",£42.00,£42.00,=B2-C2\n\
                     \"2\",£21.00,£10.00,=B3-C3\n\
                     3A,£21.00,£21.00,=B4-C4\n\
                     \"4\",£42.00,,=B5-C5\n\
                     Total,=SUM(B2:B5),=SUM(C2:C5),=SUM(D2:D5)\n\
                     Owing,=COUNTIF(D2:D5,\">0\"),\"=IF(D6>0,\"\"chase, D6\"\",\"\"\"\")\"\n";
        let inserted = insert_row(rents, 4).unwrap();
        assert_eq!(
            inserted.text,
            "Plot,Rent,Paid,Due\n\
             \"1\",£42.00,£42.00,=B2-C2\n\
             \"2\",£21.00,£10.00,=B3-C3\n\
             3A,£21.00,£21.00,=B4-C4\n\
             \n\
             \"4\",£42.00,,=B6-C6\n\
             Total,=SUM(B2:B6),=SUM(C2:C6),=SUM(D2:D6)\n\
             Owing,=COUNTIF(D2:D6,\">0\"),\"=IF(D7>0,\"\"chase, D6\"\",\"\"\"\")\"\n"
        );
        assert_eq!(inserted.changed, 6);
        assert!(inserted.notes.is_empty(), "{:?}", inserted.notes);
        assert_same_values(rents, 5);
    }

    #[test]
    fn keeps_the_file_as_written_and_moves_every_kind_of_reference() {
        let text = "\u{feff}a,b\r\n 1 , \"x, y\" \r\n=sum( $A$1 : a2 ;LOG10(2)),= A2*2 +1e2\r\n";
        assert_eq!(
            insert(text, 2),
            "\u{feff}a,b\r\n\r\n 1 , \"x, y\" \r\n=sum( $A$1 : a3 ;LOG10(2)),= A3*2 +1e2\r\n"
        );
        // A formula with a mistake still follows its cells.
        assert_eq!(
            insert("1\n2\n=SUM(A1:A2,=A2+\"x\n", 2),
            "1\n\n2\n=SUM(A1:A3,=A3+\"x\n"
        );
        // Row 9 becomes row 10, and references past the sheet move too.
        assert_eq!(insert("=A9+A10+A99\n", 1), "\n=A10+A11+A100\n");
    }

    #[test]
    fn the_new_row_can_go_at_the_end_but_not_past_it() {
        assert_eq!(insert("a\nb", 3), "a\nb\n\n");
        assert_eq!(insert("a\nb\n", 3), "a\nb\n\n");
        assert_eq!(insert("", 1), "\n");
        assert_eq!(
            insert_row("a\nb\n", 3).err().unwrap(),
            "row 4 is past the end of the sheet, which has 2 rows; the new row can be 1 to 3"
        );
    }

    #[test]
    fn points_out_formulas_that_miss_the_new_row() {
        let notes = |text: &str, row: usize| insert_row(text, row - 1).unwrap().notes;
        // Just below a list of plots, the total doesn't include the new row.
        assert_eq!(
            notes(ALLOTMENT, 8),
            [
                "D10: =SUM(D2:D7) stops just above the new row 8, so it doesn't include it",
                "E10: =SUM(E2:E7) stops just above the new row 8, so it doesn't include it",
                "E11: =ROUND(AVERAGE(E2:E7),2) stops just above the new row 8, so it doesn't include it",
            ]
        );
        // Above the first plot it doesn't either, and the running balance
        // skips the new row.
        assert_eq!(
            notes(ALLOTMENT, 2),
            [
                "D10: =SUM(D3:D8) starts just below the new row 2, so it doesn't include it",
                "E10: =SUM(E3:E8) starts just below the new row 2, so it doesn't include it",
                "E11: =ROUND(AVERAGE(E3:E8),2) starts just below the new row 2, so it doesn't include it",
            ]
        );
        assert_eq!(
            notes(ALLOTMENT, 4),
            ["F5: =F3+D5-E5 still uses F3, from above the new row 4"]
        );
        // A running total ending on its own row is fine.
        assert!(notes("1,=SUM(A$1:A1)\n2,=SUM(A$1:A2)\n", 2).is_empty());
        // Formulas lost to a missing quote can't be changed.
        assert_eq!(
            notes("\"Seeds,=A2\n1\n", 1),
            ["A2: a quote here doesn't close, so formulas in the rest of row 2 weren't changed"]
        );
    }
}
