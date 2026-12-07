//! Setting one cell of a sheet's file to what someone typed, such as a
//! payment, without touching the rest of the file.

use std::collections::HashMap;

use crate::csv;
use crate::formula::{self, CellRef};
use crate::write;

pub struct Set {
    /// The whole file with the cell set.
    pub text: String,
    /// What the cell held before, as written, or blank.
    pub was: String,
}

/// Puts `value` in `cell`, written as it would be typed into the file:
/// `£53.50`, `"3"` for a label, or a formula such as `=B13-C13`. A value
/// that needs quotes to be one cell, such as `Compost, 2 tonnes`, gets
/// them. A blank value empties the cell. A formula that can't be read is
/// refused, so a typing mistake doesn't go into the file.
pub fn set(text: &str, cell: CellRef, value: &str) -> Result<Set, String> {
    if let Some(src) = value.trim().strip_prefix('=') {
        if let Err(problem) = formula::parse(src) {
            return Err(format!("{} can't be read: {problem}", value.trim()));
        }
    }
    let rows = csv::parse(text);
    let Some(fields) = rows.get(cell.row) else {
        return Err(format!(
            "row {} is past the end of the sheet, which has {} rows; add it first with \
             ruled insert",
            cell.row + 1,
            rows.len()
        ));
    };
    if let Some(col) = fields.iter().position(|f| f.problem.is_some()) {
        if col <= cell.col {
            return Err(format!(
                "a quote in {} doesn't close, so {cell} can't be found; ruled check shows it",
                CellRef { col, row: cell.row }
            ));
        }
    }
    let was = fields
        .get(cell.col)
        .map_or("", |f| f.text.trim())
        .to_string();
    let unchanged = was == value.trim() && fields.get(cell.col).is_some_and(|f| !f.quoted);
    if unchanged || (value.trim().is_empty() && cell.col >= fields.len()) {
        return Ok(Set {
            text: text.to_string(),
            was,
        });
    }
    let new = HashMap::from([(cell, write::typed(value))]);
    Ok(Set {
        text: write::cells(text, &rows, &new),
        was,
    })
}

#[cfg(test)]
mod tests {
    use super::set;
    use crate::formula::CellRef;

    const RENTS: &str = "Plot,Rent,Paid,Due\n\
                         \"1\",£42.00,£42.00,=B2-C2\n\
                         \"2\",£42.00,,=B3-C3\r\n\
                         Total,=SUM(B2:B3),=SUM(C2:C3),=SUM(D2:D3)\n";

    fn cell(s: &str) -> CellRef {
        CellRef::parse(s).unwrap()
    }

    #[test]
    fn sets_one_cell_and_nothing_else() {
        let done = set(RENTS, cell("C3"), "£20.00").unwrap();
        assert_eq!(done.text, RENTS.replace("£42.00,,=B3", "£42.00,£20.00,=B3"));
        assert_eq!(done.was, "");
        let done = set(RENTS, cell("C2"), "£40.00").unwrap();
        assert_eq!(done.was, "£42.00");
        assert_eq!(
            done.text,
            RENTS.replacen("£42.00,£42.00", "£42.00,£40.00", 1)
        );
        // Words with a comma are put in quotes; a label stays as typed.
        let done = set(RENTS, cell("E2"), "paid late, by cheque").unwrap();
        assert!(
            done.text.contains("=B2-C2,\"paid late, by cheque\"\n"),
            "{}",
            done.text
        );
        let done = set(RENTS, cell("A3"), "\"2A\"").unwrap();
        assert!(
            done.text.contains("\n\"2A\",£42.00,,=B3-C3\r\n"),
            "{}",
            done.text
        );
        // A blank value empties the cell.
        assert_eq!(
            set(RENTS, cell("C2"), "").unwrap().text,
            RENTS.replacen("£42.00,£42.00", "£42.00,", 1)
        );
        assert_eq!(set(RENTS, cell("H2"), "").unwrap().text, RENTS);
    }

    #[test]
    fn needs_the_row_and_a_cell_that_can_be_found() {
        assert_eq!(
            set(RENTS, cell("C9"), "£1").err().unwrap(),
            "row 9 is past the end of the sheet, which has 4 rows; add it first with ruled insert"
        );
        let broken = "a,\"b,c\n";
        assert_eq!(
            set(broken, cell("C1"), "x").err().unwrap(),
            "a quote in B1 doesn't close, so C1 can't be found; ruled check shows it"
        );
        assert_eq!(set(broken, cell("A1"), "x").unwrap().text, "x,\"b,c\n");
    }

    #[test]
    fn refuses_a_formula_that_cannot_be_read() {
        assert_eq!(
            set(RENTS, cell("D3"), "=B3-C3*").err().unwrap(),
            "=B3-C3* can't be read: formula ends too soon"
        );
        assert!(set(RENTS, cell("D3"), "=B3/0").is_ok());
        // The same again changes nothing.
        assert_eq!(set(RENTS, cell("D3"), "=B3-C3").unwrap().text, RENTS);
    }
}
