//! Copying formulas down from the cell above, or right from the cell on
//! the left, with their row numbers or column letters following, so
//! `=D5+E5` copied into row 6 is `=D6+E6`, and `=SUM(B2:B7)` copied into
//! column C is `=SUM(C2:C7)`. As in other spreadsheets, a `$` keeps a row or
//! column, so `=B6/B$12` stays on row 12. Only the cells filled in change in
//! the file.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::csv::{self, Field};
use crate::formula::{self, Axis, CellRef};

/// Cells to fill.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// A cell, or a block of cells such as `F6:F20`, from its corners.
    Cells(CellRef, CellRef),
    /// Every cell of a row, counted from zero, under a formula.
    Row(usize),
    /// Every cell of a column, counted from zero, to the right of a formula.
    Column(usize),
}

impl Target {
    /// Reads `F6`, `F6:F20`, a row number such as `6` or a column letter
    /// such as `C`.
    pub fn parse(s: &str) -> Option<Target> {
        if s.chars().all(|c| c.is_ascii_digit()) {
            let row: usize = s.parse().ok()?;
            return row.checked_sub(1).map(Target::Row);
        }
        if s.chars().all(|c| c.is_ascii_alphabetic()) {
            return Some(Target::Column(CellRef::parse(&format!("{s}1"))?.col));
        }
        let (first, last) = s.split_once(':').unwrap_or((s, s));
        Some(Target::Cells(CellRef::parse(first)?, CellRef::parse(last)?))
    }
}

pub struct Filled {
    /// The whole file with the cells filled in.
    pub text: String,
    /// How many cells were filled.
    pub filled: usize,
    /// How many of them held a different formula before.
    pub replaced: usize,
}

/// The cell `minor` cells along the line `major`: down column `major` when
/// copying right, along row `major` when copying down.
fn cell_at(axis: Axis, major: usize, minor: usize) -> CellRef {
    CellRef {
        col: minor,
        row: major,
    }
    .with(axis, major)
    .with(other(axis), minor)
}

fn other(axis: Axis) -> Axis {
    match axis {
        Axis::Row => Axis::Col,
        Axis::Col => Axis::Row,
    }
}

/// Fills each target cell with the formula in the cell before it, moved on
/// one: with `Axis::Row` from the cell above, moved down a row, and with
/// `Axis::Col` from the cell on the left, moved right a column. Cells are
/// filled in order, so in `F6:F20` each one gets the formula that was just
/// put in the cell above it. A cell can only be filled if it's blank or
/// holds a formula, so typed figures are never lost.
///
/// A row number is only for copying down, and a column letter only for
/// copying right.
pub fn fill(text: &str, targets: &[Target], axis: Axis) -> Result<Filled, String> {
    let body = csv::without_bom(text);
    let chars: Vec<char> = body.chars().collect();
    let rows = csv::parse(text);
    let (word, before) = match axis {
        Axis::Row => ("row", "above"),
        Axis::Col => ("column", "to the left of"),
    };

    // For each row (copying down) or column (copying right), in order, the
    // cells in it to fill.
    let mut cells: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    let mut whole = BTreeSet::new();
    for target in targets {
        match (target, axis) {
            (&Target::Cells(a, b), _) => {
                let (first, last) = (
                    a.along(axis).min(b.along(axis)),
                    a.along(axis).max(b.along(axis)),
                );
                let side = other(axis);
                let (from, to) = (
                    a.along(side).min(b.along(side)),
                    a.along(side).max(b.along(side)),
                );
                if first == 0 {
                    let corner = cell_at(axis, 0, from);
                    return Err(match axis {
                        Axis::Row => {
                            format!("{corner} is on row 1, so there's no cell above it to copy")
                        }
                        Axis::Col => format!(
                            "{corner} is in column A, so there's no cell to its left to copy"
                        ),
                    });
                }
                for major in first..=last {
                    cells.entry(major).or_default().extend(from..=to);
                }
            }
            (&Target::Row(row), Axis::Row) | (&Target::Column(row), Axis::Col) => {
                if row == 0 {
                    return Err(format!(
                        "{word} {} has no {word} {before} it to copy",
                        axis.name(0)
                    ));
                }
                whole.insert(row);
                cells.entry(row).or_default();
            }
            (Target::Row(row), Axis::Col) => {
                return Err(format!(
                    "a row number fills from the row above, so row {} can't be copied from \
                     the left; give its cells, such as C{0}:H{0}",
                    row + 1
                ))
            }
            (Target::Column(col), Axis::Row) => {
                return Err(format!(
                    "a column letter fills from the column to the left, so column {} can't \
                     be copied from above; give its cells, such as {0}2:{0}9",
                    Axis::Col.name(*col)
                ))
            }
        }
    }

    // The formulas filled in so far, and whether to write them in quotes.
    let mut new: HashMap<CellRef, (String, bool)> = HashMap::new();
    let mut replaced = 0;
    let source = |new: &HashMap<CellRef, (String, bool)>, cell: CellRef| {
        let source = cell.with(axis, cell.along(axis) - 1);
        let fields = rows.get(source.row).map_or(&[][..], Vec::as_slice);
        formula_in(fields, new, source).map(|f| (source, f))
    };
    for (&major, minors) in &cells {
        let mut minors = minors.clone();
        if whole.contains(&major) {
            let width = match axis {
                Axis::Row => rows[major - 1].len().max(
                    new.keys()
                        .filter(|c| c.row == major - 1)
                        .map(|c| c.col + 1)
                        .max()
                        .unwrap_or(0),
                ),
                Axis::Col => rows.len(),
            };
            for minor in 0..width {
                if source(&new, cell_at(axis, major, minor))?.1.is_some() {
                    minors.insert(minor);
                }
            }
            if minors.is_empty() {
                return Err(format!(
                    "{word} {} has no formulas to copy into {word} {}",
                    axis.name(major - 1),
                    axis.name(major)
                ));
            }
        }
        for minor in minors {
            let cell = cell_at(axis, major, minor);
            let Some(fields) = rows.get(cell.row) else {
                return Err(format!(
                    "row {} is past the end of the sheet, which has {}; \
                     add it first with ruled insert",
                    cell.row + 1,
                    plural(rows.len(), "row", "rows"),
                ));
            };
            if fields.iter().any(|f| f.problem.is_some()) {
                return Err(format!(
                    "row {} has a quote that doesn't close, so its cells can't be filled",
                    cell.row + 1
                ));
            }
            let (from, found) = source(&new, cell)?;
            let Some((formula, quoted)) = found else {
                let mut message = format!("there's no formula in {from} to copy into {cell}");
                if axis == Axis::Row && cell.col > 0 {
                    let left = CellRef {
                        col: cell.col - 1,
                        ..cell
                    };
                    if formula_in(fields, &new, left)?.is_some() {
                        message.push_str(&format!("; to copy {left} from the left, add --right"));
                    }
                }
                return Err(message);
            };
            let formula = formula::moved_on(&formula, axis);
            let was = fields.get(cell.col).map_or("", |f| f.text.trim());
            if !was.is_empty() && !was.starts_with('=') {
                return Err(format!(
                    "{cell} holds {was}; only blank cells and formulas can be filled"
                ));
            }
            if !was.is_empty() && was != formula {
                replaced += 1;
            }
            new.insert(cell, (formula, quoted));
        }
    }

    let mut by_row: BTreeMap<usize, BTreeMap<usize, String>> = BTreeMap::new();
    for (cell, (formula, quoted)) in &new {
        by_row
            .entry(cell.row)
            .or_default()
            .insert(cell.col, written(formula, *quoted));
    }
    let mut edits = Vec::new();
    for (row, written) in by_row {
        let fields = &rows[row];
        let mut last = fields.len() - 1;
        let mut added = String::new();
        for (col, text) in &written {
            if *col > last {
                added.push_str(&",".repeat(col - last));
                added.push_str(text);
                last = *col;
            }
        }
        // Before the cells that are already there, so that if the last of
        // them is blank, what's added still goes after it.
        let end = fields[fields.len() - 1].end;
        edits.push((end..end, added));
        for (col, text) in written {
            if let Some(field) = fields.get(col) {
                edits.push((field.start..field.end, text));
            }
        }
    }
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut out = chars;
    for (range, text) in edits {
        out.splice(range, text.chars());
    }
    let bom = &text[..text.len() - body.len()];
    Ok(Filled {
        text: bom.chars().chain(out).collect(),
        filled: new.len(),
        replaced,
    })
}

/// The formula in `cell`, from those filled in so far or else from the row
/// it's in, and whether it was written in quotes.
fn formula_in(
    fields: &[Field],
    new: &HashMap<CellRef, (String, bool)>,
    cell: CellRef,
) -> Result<Option<(String, bool)>, String> {
    if let Some(formula) = new.get(&cell) {
        return Ok(Some(formula.clone()));
    }
    let before = &fields[..fields.len().min(cell.col + 1)];
    if before.iter().any(|f| f.problem.is_some()) {
        return Err(format!(
            "a quote in row {} doesn't close, so {cell} can't be read",
            cell.row + 1
        ));
    }
    Ok(fields
        .get(cell.col)
        .filter(|f| f.text.trim().starts_with('='))
        .map(|f| (f.text.trim().to_string(), f.quoted)))
}

/// The formula as a CSV field: in quotes if the cell it was copied from was,
/// or if it wouldn't read back the same without them.
fn written(formula: &str, quoted: bool) -> String {
    let plain = Field {
        text: formula.to_string(),
        end: formula.chars().count(),
        ..Field::default()
    };
    if !quoted && csv::parse(formula) == [vec![plain]] {
        formula.to_string()
    } else {
        format!("\"{}\"", formula.replace('"', "\"\""))
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

#[cfg(test)]
mod tests {
    use super::{fill, Target};
    use crate::formula::{Axis, CellRef};

    const RENTS: &str = "Plot,Rent,Paid,Due,Status,Share\n\
                         \"1\",£42.00,£42.00,=B2-C2,\"=IF(D2>0,\"\"owes\"\",\"\"paid\"\")\",=B2/B$7\n\
                         \"2\",£21.00,£10.00,=B3-C3,=IF(D3>0,\"owes, late\",\"paid\"),=B3/B$7\n\
                         3A,£21.00,£21.00\n\
                         3B,£21.00,£5.00,=B9,old\n\
                         \n\
                         Total,=SUM(B2:B6),=SUM(C2:C6),=SUM(D2:D6)\n";

    fn fill_in(text: &str, targets: &[&str]) -> Result<String, String> {
        let targets: Vec<Target> = targets.iter().map(|t| Target::parse(t).unwrap()).collect();
        fill(text, &targets, Axis::Row).map(|f| f.text)
    }

    fn line(text: &str, row: usize) -> String {
        text.lines().nth(row - 1).unwrap().to_string()
    }

    #[test]
    fn reads_cells_blocks_and_rows() {
        let cell = |s| CellRef::parse(s).unwrap();
        assert_eq!(
            Target::parse("f6"),
            Some(Target::Cells(cell("F6"), cell("F6")))
        );
        assert_eq!(
            Target::parse("F6:H20"),
            Some(Target::Cells(cell("F6"), cell("H20")))
        );
        assert_eq!(Target::parse("6"), Some(Target::Row(5)));
        assert_eq!(Target::parse("c"), Some(Target::Column(2)));
        for bad in ["0", "F6:", "", "6:8", "F6-"] {
            assert_eq!(Target::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn copies_a_formula_down_with_the_rows_following() {
        let filled = fill_in(RENTS, &["D4"]).unwrap();
        assert_eq!(line(&filled, 4), "3A,£21.00,£21.00,=B4-C4");
        // Only that cell changes.
        assert_eq!(
            filled.replace("3A,£21.00,£21.00,=B4-C4", "3A,£21.00,£21.00"),
            RENTS
        );
    }

    #[test]
    fn fills_a_whole_row_keeping_quotes_and_fixed_rows() {
        let filled = fill_in(RENTS, &["4"]).unwrap();
        assert_eq!(
            line(&filled, 4),
            "3A,£21.00,£21.00,=B4-C4,=IF(D4>0,\"owes, late\",\"paid\"),=B4/B$7"
        );
        // Row 5 has words where row 4 has a formula, so it's left alone.
        assert_eq!(
            fill_in(&filled, &["5"]).unwrap_err(),
            "E5 holds old; only blank cells and formulas can be filled"
        );
        let from_quoted = fill_in(
            &RENTS.replace(",=IF(D3>0,\"owes, late\",\"paid\")", ","),
            &["E3:E4"],
        );
        assert_eq!(
            line(&from_quoted.unwrap(), 4),
            "3A,£21.00,£21.00,,\"=IF(D4>0,\"\"owes\"\",\"\"paid\"\")\""
        );
    }

    #[test]
    fn fills_a_stretch_of_a_column_from_the_top() {
        let text = "n,total\n1,=SUM(A$2:A2)\n2\n3,=A4*2\n4,\r\n";
        let filled = fill(text, &[Target::parse("B3:B5").unwrap()], Axis::Row).unwrap();
        assert_eq!(
            filled.text,
            "n,total\n1,=SUM(A$2:A2)\n2,=SUM(A$2:A3)\n3,=SUM(A$2:A4)\n4,=SUM(A$2:A5)\r\n"
        );
        assert_eq!((filled.filled, filled.replaced), (3, 1));
        // A block fills each column from its own cell above.
        assert_eq!(
            fill_in("=A1,=B1+1\n\n\n", &["A2:B3"]).unwrap(),
            "=A1,=B1+1\n=A2,=B2+1\n=A3,=B3+1\n"
        );
    }

    #[test]
    fn never_writes_over_figures_and_needs_a_formula_above() {
        assert_eq!(
            fill_in(RENTS, &["E5"]).unwrap_err(),
            "there's no formula in E4 to copy into E5; to copy D5 from the left, add --right"
        );
        assert_eq!(
            fill_in(RENTS, &["D4:E5"]).unwrap_err(),
            "E5 holds old; only blank cells and formulas can be filled"
        );
        assert_eq!(
            fill_in(RENTS, &["B1"]).unwrap_err(),
            "B1 is on row 1, so there's no cell above it to copy"
        );
        assert_eq!(
            fill_in(RENTS, &["7"]).unwrap_err(),
            "row 6 has no formulas to copy into row 7"
        );
        assert_eq!(
            fill_in(RENTS, &["D9"]).unwrap_err(),
            "row 9 is past the end of the sheet, which has 7 rows; add it first with ruled insert"
        );
        assert_eq!(
            fill_in("=A1,\"x\n,\n", &["B2"]).unwrap_err(),
            "a quote in row 1 doesn't close, so B1 can't be read"
        );
        // A formula in the way is replaced.
        let filled = fill(RENTS, &[Target::parse("D4:D5").unwrap()], Axis::Row).unwrap();
        assert_eq!((filled.filled, filled.replaced), (2, 1));
        assert_eq!(line(&filled.text, 5), "3B,£21.00,£5.00,=B5-C5,old");
    }

    #[test]
    fn filling_after_inserting_gives_the_new_row_its_formulas() {
        let inserted = crate::layout::insert(RENTS, crate::formula::Axis::Row, 3)
            .unwrap()
            .text;
        let filled = fill_in(&inserted, &["4"]).unwrap();
        assert_eq!(
            line(&filled, 4),
            ",,,=B4-C4,=IF(D4>0,\"owes, late\",\"paid\"),=B4/B$8"
        );
        assert_eq!(
            line(&filled, 8),
            "Total,=SUM(B2:B7),=SUM(C2:C7),=SUM(D2:D7)"
        );
    }

    const BUDGET: &str = "Line,Jan,Feb\n\
                          Income,£400.00,£420.00\n\
                          Rent,£150.00,£150.00\n\
                          Seeds,£30.00,\n\
                          Total out,=SUM(B3:B4),=SUM(C3:C4)\n\
                          Left over,=B2-B5,=C2-C5\n\
                          Share of rent,=B3/$B$5\n";

    fn fill_right(text: &str, targets: &[&str]) -> Result<String, String> {
        let targets: Vec<Target> = targets.iter().map(|t| Target::parse(t).unwrap()).collect();
        fill(text, &targets, Axis::Col).map(|f| f.text)
    }

    #[test]
    fn copies_right_from_the_cell_on_the_left() {
        let with_march = crate::layout::insert(BUDGET, Axis::Col, 3).unwrap().text;
        let with_march = with_march.replacen("Line,Jan,Feb", "Line,Jan,Feb,Mar", 1);
        let filled = fill_right(&with_march, &["D5:D6"]).unwrap();
        assert_eq!(
            line(&filled, 5),
            "Total out,=SUM(B3:B4),=SUM(C3:C4),=SUM(D3:D4)"
        );
        assert_eq!(line(&filled, 6), "Left over,=B2-B5,=C2-C5,=D2-D5");
        // A column letter copies every formula in the column to its left,
        // and a $ keeps its column.
        let filled = fill_right(BUDGET, &["C"]).unwrap();
        assert_eq!(line(&filled, 7), "Share of rent,=B3/$B$5,=C3/$B$5");
        assert_eq!(line(&filled, 5), "Total out,=SUM(B3:B4),=SUM(C3:C4)");
        // Several columns are filled from the left in turn.
        let filled = fill_right(BUDGET, &["C7:E7"]).unwrap();
        assert_eq!(
            line(&filled, 7),
            "Share of rent,=B3/$B$5,=C3/$B$5,=D3/$B$5,=E3/$B$5"
        );
    }

    #[test]
    fn copying_right_needs_a_formula_on_the_left() {
        assert_eq!(
            fill_right(BUDGET, &["C4"]).unwrap_err(),
            "there's no formula in B4 to copy into C4"
        );
        assert_eq!(
            fill_right(BUDGET, &["A5"]).unwrap_err(),
            "A5 is in column A, so there's no cell to its left to copy"
        );
        assert_eq!(
            fill_right(BUDGET, &["A"]).unwrap_err(),
            "column A has no column to the left of it to copy"
        );
        assert_eq!(
            fill_right(BUDGET, &["B"]).unwrap_err(),
            "column A has no formulas to copy into column B"
        );
        assert_eq!(
            fill_right(BUDGET, &["C3"]).unwrap_err(),
            "there's no formula in B3 to copy into C3"
        );
        assert_eq!(
            fill_right(BUDGET, &["6"]).unwrap_err(),
            "a row number fills from the row above, so row 6 can't be copied from the left; \
             give its cells, such as C6:H6"
        );
        assert_eq!(
            fill_in(BUDGET, &["C"]).unwrap_err(),
            "a column letter fills from the column to the left, so column C can't be copied \
             from above; give its cells, such as C2:C9"
        );
    }
}
