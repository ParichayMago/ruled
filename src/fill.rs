//! Copying formulas down from the cell above, with their row numbers
//! following, so `=D5+E5` copied into row 6 is `=D6+E6`. As in other
//! spreadsheets, a `$` before a row number keeps it, so `=B6/B$12` stays
//! on row 12. Only the cells filled in change in the file.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::csv::{self, Field};
use crate::formula::{self, CellRef, Reference};

/// Cells to fill, each from the cell above it.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// A cell, or a block of cells such as `F6:F20`, from its corners.
    Cells(CellRef, CellRef),
    /// Every cell of a row, counted from zero, under a formula.
    Row(usize),
}

impl Target {
    /// Reads `F6`, `F6:F20` or a row number such as `6`.
    pub fn parse(s: &str) -> Option<Target> {
        if s.chars().all(|c| c.is_ascii_digit()) {
            let row: usize = s.parse().ok()?;
            return row.checked_sub(1).map(Target::Row);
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

/// Fills each target cell with the formula in the cell above it, moved
/// down a row. Cells are filled from the top down, so in `F6:F20` each one
/// gets the formula that was just put in the cell above it. A cell can only
/// be filled if it's blank or holds a formula, so typed figures are never
/// lost.
pub fn fill(text: &str, targets: &[Target]) -> Result<Filled, String> {
    let body = csv::without_bom(text);
    let chars: Vec<char> = body.chars().collect();
    let rows = csv::parse(text);

    let mut cells: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    let mut whole_rows = BTreeSet::new();
    for target in targets {
        match *target {
            Target::Cells(a, b) => {
                let (top, bottom) = (a.row.min(b.row), a.row.max(b.row));
                if top == 0 {
                    let corner = CellRef {
                        col: a.col.min(b.col),
                        row: 0,
                    };
                    return Err(format!(
                        "{corner} is on row 1, so there's no cell above it to copy"
                    ));
                }
                for row in top..=bottom {
                    cells
                        .entry(row)
                        .or_default()
                        .extend(a.col.min(b.col)..=a.col.max(b.col));
                }
            }
            Target::Row(0) => return Err("row 1 has no row above it to copy".into()),
            Target::Row(row) => {
                whole_rows.insert(row);
                cells.entry(row).or_default();
            }
        }
    }

    // The formulas filled in so far, and whether to write them in quotes.
    let mut new: HashMap<CellRef, (String, bool)> = HashMap::new();
    let mut replaced = 0;
    for (&row, cols) in &cells {
        let Some(fields) = rows.get(row) else {
            return Err(format!(
                "row {} is past the end of the sheet, which has {}; \
                 add it first with ruled insert",
                row + 1,
                plural(rows.len(), "row", "rows"),
            ));
        };
        if fields.iter().any(|f| f.problem.is_some()) {
            return Err(format!(
                "row {} has a quote that doesn't close, so its cells can't be filled",
                row + 1
            ));
        }
        let above = row - 1;
        let source = |new: &HashMap<CellRef, (String, bool)>, col| {
            formula_in(&rows[above], new, CellRef { col, row: above })
        };
        let mut cols = cols.clone();
        if whole_rows.contains(&row) {
            let width = rows[above].len().max(
                new.keys()
                    .filter(|c| c.row == above)
                    .map(|c| c.col + 1)
                    .max()
                    .unwrap_or(0),
            );
            for col in 0..width {
                if source(&new, col)?.is_some() {
                    cols.insert(col);
                }
            }
            if cols.is_empty() {
                return Err(format!(
                    "row {} has no formulas to copy into row {}",
                    row,
                    row + 1
                ));
            }
        }
        for col in cols {
            let cell = CellRef { col, row };
            let above = CellRef { col, row: above };
            let Some((formula, quoted)) = source(&new, col)? else {
                return Err(format!("there's no formula in {above} to copy into {cell}"));
            };
            let formula = moved_down(&formula);
            let was = fields.get(col).map_or("", |f| f.text.trim());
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

/// The formula, starting with `=`, as it would be one row lower.
pub fn moved_down(formula: &str) -> String {
    let mut chars: Vec<char> = formula.chars().collect();
    let src = formula.strip_prefix('=').unwrap_or(formula);
    let offset = chars.len() - src.chars().count();
    let mut rows = Vec::new();
    for reference in formula::references(src) {
        match reference {
            Reference::Cell(w) => rows.push(w),
            Reference::Range(a, b) => rows.extend([a, b]),
        }
    }
    for w in rows.iter().rev().filter(|w| !w.row_fixed) {
        let digits = w.row_digits.start + offset..w.row_digits.end + offset;
        chars.splice(digits, (w.cell.row + 2).to_string().chars());
    }
    chars.into_iter().collect()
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
    use crate::formula::CellRef;

    const RENTS: &str = "Plot,Rent,Paid,Due,Status,Share\n\
                         \"1\",£42.00,£42.00,=B2-C2,\"=IF(D2>0,\"\"owes\"\",\"\"paid\"\")\",=B2/B$7\n\
                         \"2\",£21.00,£10.00,=B3-C3,=IF(D3>0,\"owes, late\",\"paid\"),=B3/B$7\n\
                         3A,£21.00,£21.00\n\
                         3B,£21.00,£5.00,=B9,old\n\
                         \n\
                         Total,=SUM(B2:B6),=SUM(C2:C6),=SUM(D2:D6)\n";

    fn fill_in(text: &str, targets: &[&str]) -> Result<String, String> {
        let targets: Vec<Target> = targets.iter().map(|t| Target::parse(t).unwrap()).collect();
        fill(text, &targets).map(|f| f.text)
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
        for bad in ["0", "F6:", "F", "", "6:8"] {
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
        let filled = fill(text, &[Target::parse("B3:B5").unwrap()]).unwrap();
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
            "there's no formula in E4 to copy into E5"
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
        let filled = fill(RENTS, &[Target::parse("D4:D5").unwrap()]).unwrap();
        assert_eq!((filled.filled, filled.replaced), (2, 1));
        assert_eq!(line(&filled.text, 5), "3B,£21.00,£5.00,=B5-C5,old");
    }

    #[test]
    fn filling_after_inserting_gives_the_new_row_its_formulas() {
        let inserted = crate::rows::insert_row(RENTS, 3).unwrap().text;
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
}
