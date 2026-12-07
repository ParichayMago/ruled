//! Adding and removing rows in a sheet's file, with the formulas changed to
//! follow the cells they used. The rest of the file is kept exactly as it
//! was written: only the line added or removed and the row numbers that
//! moved change.

use std::collections::HashMap;
use std::ops::Range;

use crate::csv::{self, Field};
use crate::fill;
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

pub struct Deleted {
    /// The whole file without the row.
    pub text: String,
    /// How many formulas were changed.
    pub changed: usize,
    /// The row that was taken out, as it was written, without its line
    /// break.
    pub removed: String,
    /// Formulas filled down a column, such as a running balance, that used
    /// the row and now use the row above it instead.
    pub carried_on: Vec<String>,
    /// Lines whose formulas couldn't be changed.
    pub notes: Vec<String>,
}

/// Which end of a reference a row number is.
#[derive(Clone, Copy, PartialEq)]
enum End {
    /// A single cell, or both ends of a range along one row.
    Cell,
    /// The top row of a range.
    First,
    /// The bottom row of a range.
    Last,
}

/// The ends of a reference, with which end each is.
fn ends(reference: &Reference) -> Vec<(&Written, End)> {
    match reference {
        Reference::Cell(w) => vec![(w, End::Cell)],
        Reference::Range(a, b) if a.cell.row == b.cell.row => {
            vec![(a, End::Cell), (b, End::Cell)]
        }
        Reference::Range(a, b) if a.cell.row <= b.cell.row => vec![(a, End::First), (b, End::Last)],
        Reference::Range(a, b) => vec![(a, End::Last), (b, End::First)],
    }
}

/// A formula cell in the sheet.
struct Formula<'a> {
    row: usize,
    col: usize,
    field: &'a Field,
    /// Where the formula after `=` starts in the field's text.
    offset: usize,
    refs: Vec<Reference>,
}

impl Formula<'_> {
    fn text(&self) -> &str {
        self.field.text.trim()
    }

    /// Gives each row number the one `new_row` says. Adds the changes to the
    /// file to `edits`, and returns the formula's new text if it changed.
    fn renumber(
        &self,
        chars: &[char],
        new_row: impl Fn(usize, End) -> usize,
        edits: &mut Vec<(Range<usize>, String)>,
    ) -> Option<String> {
        let mut renumbered = Vec::new();
        for reference in &self.refs {
            for (w, end) in ends(reference) {
                let row = new_row(w.cell.row, end);
                if row != w.cell.row {
                    let digits = w.row_digits.start + self.offset..w.row_digits.end + self.offset;
                    renumbered.push((digits, (row + 1).to_string()));
                }
            }
        }
        if renumbered.is_empty() {
            return None;
        }
        renumbered.sort_by_key(|(digits, _)| std::cmp::Reverse(digits.start));
        let positions = csv::positions(chars, self.field);
        let mut new_text: Vec<char> = self.field.text.chars().collect();
        for (digits, number) in renumbered {
            let raw = positions[digits.start]..positions[digits.end - 1] + 1;
            edits.push((raw, number.clone()));
            new_text.splice(digits, number.chars());
        }
        Some(new_text.into_iter().collect::<String>().trim().to_string())
    }
}

/// The sheet's formulas, and the rows lost to a quote that doesn't close
/// whose lost cells look like they held formulas, with the cell the quote
/// is in.
fn formulas(rows: &[Vec<Field>]) -> (Vec<Formula<'_>>, Vec<CellRef>) {
    let mut found = Vec::new();
    let mut unreadable = Vec::new();
    for (row, fields) in rows.iter().enumerate() {
        for (col, field) in fields.iter().enumerate() {
            if field.problem.is_some() {
                if field.text.contains('=') {
                    unreadable.push(CellRef { col, row });
                }
                continue;
            }
            let Some(src) = field.text.trim().strip_prefix('=') else {
                continue;
            };
            found.push(Formula {
                row,
                col,
                field,
                offset: field.text.chars().take_while(|ch| *ch != '=').count() + 1,
                refs: formula::references(src),
            });
        }
    }
    (found, unreadable)
}

fn unreadable_note(cell: CellRef) -> String {
    format!(
        "{cell}: a quote here doesn't close, so formulas in the rest of row {} weren't changed",
        cell.row + 1
    )
}

/// Makes the changes, latest first so earlier positions stay put, and puts
/// back any byte order mark `text` had.
fn apply(text: &str, chars: Vec<char>, mut edits: Vec<(Range<usize>, String)>) -> String {
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut out = chars;
    for (range, new) in edits {
        out.splice(range, new.chars());
    }
    let body = csv::without_bom(text);
    let bom = &text[..text.len() - body.len()];
    bom.chars().chain(out).collect()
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
    let mut edits = Vec::new();
    let mut changed = 0;
    let (formulas, unreadable) = formulas(&rows);
    let mut notes: Vec<String> = unreadable
        .into_iter()
        .map(|cell| {
            unreadable_note(CellRef {
                col: cell.col,
                row: moved(cell.row),
            })
        })
        .collect();
    for formula in &formulas {
        let cell = CellRef {
            col: formula.col,
            row: moved(formula.row),
        };
        let new_text = formula.renumber(&chars, |row, _| moved(row), &mut edits);
        if new_text.is_some() {
            changed += 1;
        }
        let new_text = new_text.as_deref().unwrap_or(formula.text());
        notes.extend(notes_for(new_text, cell, formula.row, at, &formula.refs));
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

    Ok(Inserted {
        text: apply(text, chars, edits),
        changed,
        notes,
    })
}

/// Takes out row `at`, counted from zero, so the rows below move up one.
/// References to them move with them, and a range across the row, such as a
/// total, shrinks to close up the gap. If any cell outside the row uses one
/// of its cells directly, or a range wholly inside it, nothing is changed
/// and the error lists those cells, because their formulas would have
/// nothing left to use.
///
/// The exception is a formula filled down a column, such as a running
/// balance, which is the formula above it moved down a row. That carries on
/// from the row above the one taken out, so in a cash book where row 9 is
/// taken out, `=F9+D10-E10` becomes `=F8+D9-E9`, keeping the same distance
/// to each row as the rest of its column.
pub fn delete_row(text: &str, at: usize) -> Result<Deleted, String> {
    let body = csv::without_bom(text);
    let chars: Vec<char> = body.chars().collect();
    let rows = csv::parse(text);
    if at >= rows.len() {
        return Err(format!(
            "there's no row {}; the sheet has {}",
            at + 1,
            plural(rows.len(), "row", "rows")
        ));
    }
    let (formulas, unreadable) = formulas(&rows);
    let by_cell: HashMap<(usize, usize), &Formula> =
        formulas.iter().map(|f| ((f.row, f.col), f)).collect();
    // Whether a formula is the one above it moved down a row.
    let filled_down = |formula: &Formula| {
        let Some(above) = formula
            .row
            .checked_sub(1)
            .and_then(|row| by_cell.get(&(row, formula.col)))
        else {
            return false;
        };
        let moved = fill::moved_down(above.text());
        match (
            formula::parse(&moved[1..]),
            formula::parse(&formula.text()[1..]),
        ) {
            (Ok(a), Ok(b)) => a == b,
            _ => moved == formula.text(),
        }
    };

    let mut users = Vec::new();
    let mut carried = Vec::new();
    for formula in formulas.iter().filter(|f| f.row != at) {
        let used: Vec<&Reference> = formula
            .refs
            .iter()
            .filter(|r| match r {
                Reference::Cell(w) => w.cell.row == at,
                Reference::Range(a, b) => a.cell.row == at && b.cell.row == at,
            })
            .collect();
        if used.is_empty() {
            continue;
        }
        let relative = used.iter().all(|r| match r {
            Reference::Cell(w) => !w.row_fixed,
            Reference::Range(a, b) => !a.row_fixed && !b.row_fixed,
        });
        if at > 0 && formula.row > at && relative && filled_down(formula) {
            carried.push(formula);
            continue;
        }
        let mut names: Vec<String> = Vec::new();
        for r in used {
            let name = match r {
                Reference::Cell(w) => w.cell.to_string(),
                Reference::Range(a, b) => format!("{}:{}", a.cell, b.cell),
            };
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let cell = CellRef {
            col: formula.col,
            row: formula.row,
        };
        users.push(format!(
            "  {cell}: {} uses {}",
            formula.text(),
            names.join(", ")
        ));
    }
    if !users.is_empty() {
        return Err(format!(
            "{} {} it:\n{}\nChange {} so {} use row {}, then take the row out.",
            plural(users.len(), "cell", "cells"),
            if users.len() == 1 { "uses" } else { "use" },
            users.join("\n"),
            if users.len() == 1 {
                "that formula"
            } else {
                "those formulas"
            },
            if users.len() == 1 {
                "it doesn't"
            } else {
                "they don't"
            },
            at + 1
        ));
    }

    let moved = |row: usize| if row > at { row - 1 } else { row };
    // A range's top row taken out leaves the row below it at the top. Any
    // other use of the row is a formula carrying on from the row above.
    let new_row = |row: usize, end: End| match end {
        End::First if row == at => at,
        _ if row == at => at - 1,
        _ => moved(row),
    };
    let mut edits = Vec::new();
    let mut changed = 0;
    let mut carried_on = Vec::new();
    for formula in formulas.iter().filter(|f| f.row != at) {
        let Some(new_text) = formula.renumber(&chars, new_row, &mut edits) else {
            continue;
        };
        changed += 1;
        if carried.iter().any(|f| std::ptr::eq(*f, formula)) {
            let cell = CellRef {
                col: formula.col,
                row: moved(formula.row),
            };
            carried_on.push(format!("{cell}: {new_text}"));
        }
    }
    let notes = unreadable
        .into_iter()
        .filter(|cell| cell.row != at)
        .map(|cell| {
            unreadable_note(CellRef {
                col: cell.col,
                row: moved(cell.row),
            })
        })
        .collect();

    let start = rows[at][0].start;
    let end = rows.get(at + 1).map_or(chars.len(), |row| row[0].start);
    let removed: String = chars[start..end].iter().collect();
    let removed = removed.trim_end_matches(['\r', '\n']).to_string();
    edits.push((start..end, String::new()));

    Ok(Deleted {
        text: apply(text, chars, edits),
        changed,
        removed,
        carried_on,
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
    use super::{delete_row, insert_row};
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

    const PLOTS: &str = "Plot,Rent,Paid,Due,Status\n\
                         \"5\",£42.00,£42.00,=B2-C2,\"=IF(D2>0,\"\"owes\"\",\"\"paid\"\")\"\n\
                         6A,£21.00,£21.00,=B3-C3,\"=IF(D3>0,\"\"owes\"\",\"\"paid\"\")\"\n\
                         6B,£21.00,,=B4-C4,\"=IF(D4>0,\"\"owes\"\",\"\"paid\"\")\"\n\
                         \"7\",£42.00,£40.00,=B5-C5,\"=IF(D5>0,\"\"owes\"\",\"\"paid\"\")\"\n\
                         \n\
                         Total,=SUM(B2:B5),=SUM(C2:C5),=SUM(D2:D5),\"=COUNTIF(E2:E5,\"\"owes\"\")\"\n\
                         Share of 7,=B5/B$7\n";

    fn delete(text: &str, row: usize) -> String {
        delete_row(text, row - 1).unwrap().text
    }

    #[test]
    fn taking_out_a_plot_closes_up_the_formulas_and_totals() {
        let deleted = delete_row(PLOTS, 3).unwrap();
        assert_eq!(
            deleted.text,
            "Plot,Rent,Paid,Due,Status\n\
             \"5\",£42.00,£42.00,=B2-C2,\"=IF(D2>0,\"\"owes\"\",\"\"paid\"\")\"\n\
             6A,£21.00,£21.00,=B3-C3,\"=IF(D3>0,\"\"owes\"\",\"\"paid\"\")\"\n\
             \"7\",£42.00,£40.00,=B4-C4,\"=IF(D4>0,\"\"owes\"\",\"\"paid\"\")\"\n\
             \n\
             Total,=SUM(B2:B4),=SUM(C2:C4),=SUM(D2:D4),\"=COUNTIF(E2:E4,\"\"owes\"\")\"\n\
             Share of 7,=B4/B$6\n"
        );
        assert_eq!(deleted.changed, 7);
        assert_eq!(
            deleted.removed,
            "6B,£21.00,,=B4-C4,\"=IF(D4>0,\"\"owes\"\",\"\"paid\"\")\""
        );
        assert!(deleted.notes.is_empty());
    }

    /// Taking out a row gives the same values as blanking it, with the rows
    /// below moved up.
    fn assert_closes_up(before: &str, row: usize) {
        let after = delete(before, row);
        let blanked: Vec<&str> = before
            .split('\n')
            .enumerate()
            .map(|(i, line)| if i + 1 == row { "" } else { line })
            .collect();
        let mut old = Sheet::from_csv(&blanked.join("\n")).evaluate_on(0);
        old.remove(row - 1);
        let new = Sheet::from_csv(&after).evaluate_on(0);
        for (r, values) in old.iter().enumerate() {
            let new_row = new.get(r).cloned().unwrap_or_default();
            let width = values.len().max(new_row.len());
            let pad = |v: &[Value]| {
                let mut v = v.to_vec();
                v.resize(width, Value::Empty);
                v
            };
            assert_eq!(pad(&new_row), pad(values), "row {} of {after}", r + 1);
        }
    }

    #[test]
    fn every_other_cell_keeps_its_value() {
        // Row 5 is used by the share of plot 7.
        for row in 1..=4 {
            assert_closes_up(PLOTS, row);
            assert_closes_up(&PLOTS.replace('\n', "\r\n"), row);
        }
        assert_closes_up(ALLOTMENT, 1);
        assert_closes_up(ALLOTMENT, 8);
    }

    #[test]
    fn will_not_take_out_a_row_other_cells_use() {
        // The first balance has none above it to carry on from.
        assert_eq!(
            delete_row(ALLOTMENT, 1).err().unwrap(),
            "1 cell uses it:\n  F3: =F2+D3-E3 uses F2\n\
             Change that formula so it doesn't use row 2, then take the row out."
        );
        // Nor does a fixed row, or a formula that isn't the one above it
        // moved down.
        assert_eq!(
            delete_row("1\n=A1+1\n=A$2+A2\n=A$2+A3\n", 1).err().unwrap(),
            "2 cells use it:\n  A3: =A$2+A2 uses A2\n  A4: =A$2+A3 uses A2\n\
             Change those formulas so they don't use row 2, then take the row out."
        );
        let text = "1,2,3\n=A1*2,=SUM(A1:C1),=B1\n=B2+A1+C1:A1,=SUM(A1:A2)\n";
        assert_eq!(
            delete_row(text, 0).err().unwrap(),
            "4 cells use it:\n  A2: =A1*2 uses A1\n  B2: =SUM(A1:C1) uses A1:C1\n  \
             C2: =B1 uses B1\n  A3: =B2+A1+C1:A1 uses A1, C1:A1\n\
             Change those formulas so they don't use row 1, then take the row out."
        );
        // A cell can use its own row, and a total can cover it.
        assert_eq!(delete("=B1,=SUM(A1:A2)\n2\n", 1), "2\n");
        assert_eq!(delete("1\n2\n=SUM(A1:A2)\n", 2), "1\n=SUM(A1:A1)\n");
    }

    #[test]
    fn ranges_shrink_from_whichever_end_is_on_the_row() {
        let text = "=SUM(D2:D5)+SUM(D5:D9)+SUM(D9:D$5)+SUM($D$1:D10)+D4+D6\n2\n3\n4\n5\n6\n";
        assert_eq!(
            delete_row(text, 4).unwrap().text,
            "=SUM(D2:D4)+SUM(D5:D8)+SUM(D8:D$5)+SUM($D$1:D9)+D4+D5\n2\n3\n4\n6\n"
        );
    }

    #[test]
    fn takes_out_the_whole_line_wherever_it_is() {
        assert_eq!(delete("\u{feff}a\r\nb\r\nc\r\n", 2), "\u{feff}a\r\nc\r\n");
        assert_eq!(delete("a\nb", 2), "a\n");
        assert_eq!(delete("a\n\n", 2), "a\n");
        assert_eq!(delete("a\n", 1), "");
        assert_eq!(delete("\"multi\nline\",x\ny\n", 1), "y\n");
        assert_eq!(delete_row("a\nb\n", 1).unwrap().removed, "b");
        assert_eq!(
            delete_row("a\nb\n", 2).err().unwrap(),
            "there's no row 3; the sheet has 2 rows"
        );
        let deleted = delete_row("a\n\"x,=A1\n=A3\nb\n", 0).unwrap();
        assert_eq!(deleted.text, "\"x,=A1\n=A2\nb\n");
        assert_eq!(
            deleted.notes,
            ["A1: a quote here doesn't close, so formulas in the rest of row 1 weren't changed"]
        );
    }

    /// The example cash book with the compost entered twice.
    fn doubled_compost() -> String {
        ALLOTMENT
            .replace(
                "=F5+D6-E6\n",
                "=F5+D6-E6\n2026-05-02,\"Compost, 2 tonnes\",Supplies,,90,=F6+D7-E7\n",
            )
            .replace(
                "padlocks,Repairs,,12.99,=F6+D7-E7",
                "padlocks,Repairs,,12.99,=F7+D8-E8",
            )
            .replace("D2:D7", "D2:D8")
            .replace("E2:E7", "E2:E8")
            .replace("=D9-E9", "=D10-E10")
    }

    #[test]
    fn taking_out_a_doubled_entry_carries_the_balance_on() {
        let doubled = doubled_compost();
        assert_eq!(doubled.lines().count(), ALLOTMENT.lines().count() + 1);
        assert_eq!(
            doubled.lines().nth(7),
            Some("2026-06-14,Shed padlocks,Repairs,,12.99,=F7+D8-E8")
        );
        // Either copy can go, and the balance carries on as if it had only
        // been entered once.
        let deleted = delete_row(&doubled, 6).unwrap();
        assert_eq!(deleted.text, ALLOTMENT);
        assert_eq!(deleted.carried_on, ["F7: =F6+D7-E7"]);
        assert_eq!(deleted.changed, 5);
        let deleted = delete_row(&doubled, 5).unwrap();
        assert_eq!(deleted.text, ALLOTMENT);
        assert_eq!(deleted.carried_on, ["F6: =F5+D6-E6"]);
        // Every entry in the middle can be taken out the same way.
        for row in 3..=7 {
            let deleted = delete_row(ALLOTMENT, row - 1).unwrap();
            assert_eq!(deleted.carried_on.len(), usize::from(row < 7), "row {row}");
        }
    }

    #[test]
    fn a_formula_filled_down_carries_on_however_it_is_written() {
        // With spaces and small letters.
        let text = "1,2\n3,4,=SUM(A2:B2)\n5,6,= sum(a3:b3)+c2\n7,8,=SUM(A4:B4)+C3\n";
        let deleted = delete_row(text, 2).unwrap();
        assert_eq!(deleted.text, "1,2\n3,4,=SUM(A2:B2)\n7,8,=SUM(A3:B3)+C2\n");
        assert_eq!(deleted.carried_on, ["C3: =SUM(A3:B3)+C2"]);
        // A range along the row taken out moves to the row above it.
        let deleted = delete_row("1,2\n3,4\n=SUM(A1:B1)\n=SUM(A2:B2)\n", 1).unwrap();
        assert_eq!(deleted.text, "1,2\n=SUM(A1:B1)\n=SUM(A1:B1)\n");
    }
}
