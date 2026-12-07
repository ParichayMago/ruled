//! Adding and taking out rows and columns in a sheet's file, with the
//! formulas changed to follow the cells they used. The rest of the file is
//! kept exactly as it was written: only the line or cells added or removed
//! and the row numbers or column letters that moved change.

use std::collections::HashMap;
use std::ops::Range;

use crate::csv::{self, Field};
use crate::formula::{self, Axis, CellRef, Reference, Written};

#[derive(Debug)]
pub struct Inserted {
    /// The whole file with the new row or column in it.
    pub text: String,
    /// How many formulas were changed.
    pub changed: usize,
    /// Formulas that may need a look, such as a total that stops just
    /// above the new row and so doesn't include it, and lines whose formulas
    /// couldn't be changed.
    pub notes: Vec<String>,
}

#[derive(Debug)]
pub struct Deleted {
    /// The whole file without the row or column.
    pub text: String,
    /// How many formulas were changed.
    pub changed: usize,
    /// What was taken out: a row as it was written, without its line break,
    /// or the filled cells of a column.
    pub removed: String,
    /// Formulas filled down a column or across a row, such as a running
    /// balance, that used the row or column and now use the one before it.
    pub carried_on: Vec<String>,
    /// Lines whose formulas couldn't be changed.
    pub notes: Vec<String>,
}

/// Which end of a reference a row or column is.
#[derive(Clone, Copy, PartialEq)]
enum End {
    /// A single cell, or both ends of a range along one row or column.
    Cell,
    /// The top row or left column of a range.
    First,
    /// The bottom row or right column of a range.
    Last,
}

/// The ends of a reference, with which end each is along `axis`.
fn ends(reference: &Reference, axis: Axis) -> Vec<(&Written, End)> {
    match reference {
        Reference::Cell(w) => vec![(w, End::Cell)],
        Reference::Range(a, b) => match a.cell.along(axis).cmp(&b.cell.along(axis)) {
            std::cmp::Ordering::Equal => vec![(a, End::Cell), (b, End::Cell)],
            std::cmp::Ordering::Less => vec![(a, End::First), (b, End::Last)],
            std::cmp::Ordering::Greater => vec![(a, End::Last), (b, End::First)],
        },
    }
}

/// Whether a reference is to a single row or column `at`: a cell in it, or
/// a range that lies along it.
fn only_in(reference: &Reference, axis: Axis, at: usize) -> bool {
    match reference {
        Reference::Cell(w) => w.cell.along(axis) == at,
        Reference::Range(a, b) => a.cell.along(axis) == at && b.cell.along(axis) == at,
    }
}

/// How the reference is written, such as `E2` or `E2:E9`.
fn name(reference: &Reference) -> String {
    match reference {
        Reference::Cell(w) => w.cell.to_string(),
        Reference::Range(a, b) => format!("{}:{}", a.cell, b.cell),
    }
}

/// A formula cell in the sheet.
struct Formula<'a> {
    cell: CellRef,
    field: &'a Field,
    /// Where the formula after `=` starts in the field's text.
    offset: usize,
    refs: Vec<Reference>,
}

impl Formula<'_> {
    fn text(&self) -> &str {
        self.field.text.trim()
    }

    /// Gives each row or column the one `new_index` says. Adds the changes
    /// to the file to `edits`, and returns the formula's new text if it
    /// changed.
    fn renumber(
        &self,
        chars: &[char],
        axis: Axis,
        new_index: impl Fn(usize, End) -> usize,
        edits: &mut Vec<(Range<usize>, String)>,
    ) -> Option<String> {
        let mut renumbered = Vec::new();
        for reference in &self.refs {
            for (w, end) in ends(reference, axis) {
                let index = new_index(w.cell.along(axis), end);
                if index != w.cell.along(axis) {
                    let span = w.span(axis);
                    renumbered.push((
                        span.start + self.offset..span.end + self.offset,
                        axis.name(index),
                    ));
                }
            }
        }
        if renumbered.is_empty() {
            return None;
        }
        renumbered.sort_by_key(|(span, _)| std::cmp::Reverse(span.start));
        let positions = csv::positions(chars, self.field);
        let mut new_text: Vec<char> = self.field.text.chars().collect();
        for (span, name) in renumbered {
            let raw = positions[span.start]..positions[span.end - 1] + 1;
            edits.push((raw, name.clone()));
            new_text.splice(span, name.chars());
        }
        Some(new_text.into_iter().collect::<String>().trim().to_string())
    }
}

/// The sheet's formulas, and the cells with a quote that doesn't close
/// whose lost text looks like it held formulas.
fn formulas(rows: &[Vec<Field>]) -> (Vec<Formula<'_>>, Vec<CellRef>) {
    let mut found = Vec::new();
    let mut unreadable = Vec::new();
    for (row, fields) in rows.iter().enumerate() {
        for (col, field) in fields.iter().enumerate() {
            let cell = CellRef { col, row };
            if field.problem.is_some() {
                if field.text.contains('=') {
                    unreadable.push(cell);
                }
                continue;
            }
            let Some(src) = field.text.trim().strip_prefix('=') else {
                continue;
            };
            found.push(Formula {
                cell,
                field,
                offset: field.text.chars().take_while(|ch| *ch != '=').count() + 1,
                refs: formula::references(src),
            });
        }
    }
    (found, unreadable)
}

/// Whether two formulas, starting with `=`, are the same, ignoring spaces
/// and capitals if they can be read.
fn same_formula(a: &str, b: &str) -> bool {
    match (formula::parse(&a[1..]), formula::parse(&b[1..])) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

fn unreadable_note(cell: CellRef) -> String {
    format!(
        "{cell}: a quote here doesn't close, so formulas in the rest of row {} weren't changed",
        cell.row + 1
    )
}

/// The cells can't be moved along a row that has a quote that doesn't
/// close in a column before `before`, because the cells after that quote
/// are lost.
fn check_readable(rows: &[Vec<Field>], before: usize) -> Result<(), String> {
    for (row, fields) in rows.iter().enumerate() {
        if let Some(col) = fields.iter().position(|f| f.problem.is_some()) {
            if col < before {
                return Err(format!(
                    "a quote in {} doesn't close, so the cells after it on row {} can't be \
                     moved; ruled check shows it",
                    CellRef { col, row },
                    row + 1
                ));
            }
        }
    }
    Ok(())
}

/// The number of rows, or of columns in the widest row.
fn size(rows: &[Vec<Field>], axis: Axis) -> usize {
    match axis {
        Axis::Row => rows.len(),
        Axis::Col => rows.iter().map(Vec::len).max().unwrap_or(0),
    }
}

/// `above` or `left of`, `below` or `right of`, and `from above` or `to
/// the left of`.
fn sides(axis: Axis) -> (&'static str, &'static str, &'static str) {
    match axis {
        Axis::Row => ("above", "below", "from above"),
        Axis::Col => ("left of", "right of", "to the left of"),
    }
}

/// Something to say about a formula. Taking out or putting in a column
/// changes a formula on every row, so for columns the lines for formulas
/// filled down a column are put together into one, such as
/// `F2:F9: =B2+E2, and the same down to F9, use E2 and the cells below it`.
struct Line {
    cell: CellRef,
    formula: String,
    /// What kind of thing is said, to tell which lines can go together.
    kind: &'static str,
    /// What's said about one formula, and about several.
    one: String,
    many: String,
}

fn say(mut lines: Vec<Line>, together: bool) -> Vec<String> {
    let line = |l: &Line| {
        let mut s = format!("{}: {}", l.cell, l.formula);
        if !l.one.is_empty() {
            s.push(' ');
            s.push_str(&l.one);
        }
        s
    };
    if !together {
        return lines.iter().map(line).collect();
    }
    lines.sort_by_key(|l| (l.cell.col, l.cell.row));
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let first = &lines[i];
        let mut j = i + 1;
        while j < lines.len() {
            let (prev, next) = (&lines[j - 1], &lines[j]);
            let follows = next.cell.col == first.cell.col
                && next.cell.row == prev.cell.row + 1
                && next.kind == first.kind
                && same_formula(&formula::moved_on(&prev.formula, Axis::Row), &next.formula);
            if !follows {
                break;
            }
            j += 1;
        }
        if j == i + 1 {
            out.push(line(first));
        } else {
            let last = lines[j - 1].cell;
            let mut s = format!(
                "{}:{last}: {}, and the same down to {last}",
                first.cell, first.formula
            );
            if !first.many.is_empty() {
                s.push_str(", ");
                s.push_str(&first.many);
            }
            out.push(s);
        }
        i = j;
    }
    out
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

/// Puts a blank row or column in at `at`, counted from zero, so the one
/// that was there and every one after it move along one. References to
/// them move with them, so a range across the new row or column, such as a
/// total, grows to cover it.
pub fn insert(text: &str, axis: Axis, at: usize) -> Result<Inserted, String> {
    let body = csv::without_bom(text);
    let chars: Vec<char> = body.chars().collect();
    let rows = csv::parse(text);
    let size = size(&rows, axis);
    let word = axis.word();
    if at > size {
        return Err(format!(
            "{word} {} is past the end of the sheet, which has {}; the new {word} can be {} to {}",
            axis.name(at),
            plural(size, word, &format!("{word}s")),
            axis.name(0),
            axis.name(size)
        ));
    }
    if axis == Axis::Col {
        check_readable(&rows, at)?;
    }
    let moved = |i: usize| if i >= at { i + 1 } else { i };

    // Changes to make, as character positions in `chars` and new text.
    let mut edits = Vec::new();
    let mut changed = 0;
    let (formulas, unreadable) = formulas(&rows);
    let mut notes: Vec<String> = unreadable
        .into_iter()
        .map(|cell| unreadable_note(cell.with(axis, moved(cell.along(axis)))))
        .collect();
    let mut lines = Vec::new();
    for formula in &formulas {
        let cell = formula.cell.with(axis, moved(formula.cell.along(axis)));
        let new_text = formula.renumber(&chars, axis, |i, _| moved(i), &mut edits);
        if new_text.is_some() {
            changed += 1;
        }
        let new_text = new_text.as_deref().unwrap_or(formula.text());
        lines.extend(notes_for(new_text, cell, formula, axis, at));
    }
    notes.extend(say(lines, axis == Axis::Col));

    match axis {
        Axis::Row => {
            let line_break = if body.contains("\r\n") { "\r\n" } else { "\n" };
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
        }
        Axis::Col => {
            for field in rows.iter().filter_map(|fields| fields.get(at)) {
                edits.push((field.start..field.start, ",".to_string()));
            }
        }
    }

    Ok(Inserted {
        text: apply(text, chars, edits),
        changed,
        notes,
    })
}

/// Takes out row or column `at`, counted from zero, so the ones after it
/// move back one. References to them move with them, and a range across
/// it, such as a total, shrinks to close up the gap. If any cell outside it
/// uses one of its cells directly, or a range lying along it, nothing is
/// changed and the error lists those cells, because their formulas would
/// have nothing left to use.
///
/// The exception is a formula filled down a column or across a row, such
/// as a running balance, which is the formula before it moved on one. That
/// carries on from the row or column before the one taken out, so in a cash
/// book where row 9 is taken out, `=F9+D10-E10` becomes `=F8+D9-E9`,
/// keeping the same distance to each row as the rest of its column.
pub fn delete(text: &str, axis: Axis, at: usize) -> Result<Deleted, String> {
    let body = csv::without_bom(text);
    let chars: Vec<char> = body.chars().collect();
    let rows = csv::parse(text);
    let size = size(&rows, axis);
    let word = axis.word();
    if at >= size {
        return Err(format!(
            "there's no {word} {}; the sheet has {}",
            axis.name(at),
            plural(size, word, &format!("{word}s"))
        ));
    }
    if axis == Axis::Col {
        check_readable(&rows, at + 1)?;
    }
    let (formulas, unreadable) = formulas(&rows);
    let by_cell: HashMap<CellRef, &Formula> = formulas.iter().map(|f| (f.cell, f)).collect();
    // Whether a formula is the one before it moved on by one.
    let filled_on = |formula: &Formula| {
        let before = formula
            .cell
            .along(axis)
            .checked_sub(1)
            .and_then(|i| by_cell.get(&formula.cell.with(axis, i)));
        before.is_some_and(|before| {
            same_formula(&formula::moved_on(before.text(), axis), formula.text())
        })
    };
    let kept = || formulas.iter().filter(|f| f.cell.along(axis) != at);

    let mut users = Vec::new();
    let mut carried = Vec::new();
    for formula in kept() {
        let used: Vec<&Reference> = formula
            .refs
            .iter()
            .filter(|r| only_in(r, axis, at))
            .collect();
        if used.is_empty() {
            continue;
        }
        let relative = used
            .iter()
            .all(|r| ends(r, axis).iter().all(|(w, _)| !w.fixed(axis)));
        if at > 0 && formula.cell.along(axis) > at && relative && filled_on(formula) {
            carried.push(formula.cell);
            continue;
        }
        let mut names: Vec<String> = Vec::new();
        for r in used {
            if !names.contains(&name(r)) {
                names.push(name(r));
            }
        }
        let names = names.join(", ");
        users.push(Line {
            cell: formula.cell,
            formula: formula.text().to_string(),
            kind: "uses",
            one: format!("uses {names}"),
            many: format!("use {names} and the cells below"),
        });
    }
    if !users.is_empty() {
        let n = users.len();
        return Err(format!(
            "{} {} it:\n  {}\nChange {} so {} use {word} {}, then take the {word} out.",
            plural(n, "cell", "cells"),
            if n == 1 { "uses" } else { "use" },
            say(users, axis == Axis::Col).join("\n  "),
            if n == 1 {
                "that formula"
            } else {
                "those formulas"
            },
            if n == 1 { "it doesn't" } else { "they don't" },
            axis.name(at)
        ));
    }

    let moved = |i: usize| if i > at { i - 1 } else { i };
    // A range's first row or column taken out leaves the next one first.
    // Any other use of it is a formula carrying on from the one before.
    let new_index = |i: usize, end: End| match end {
        End::First if i == at => at,
        _ if i == at => at - 1,
        _ => moved(i),
    };
    let mut edits = Vec::new();
    let mut changed = 0;
    let mut carried_on = Vec::new();
    for formula in kept() {
        let Some(new_text) = formula.renumber(&chars, axis, new_index, &mut edits) else {
            continue;
        };
        changed += 1;
        if carried.contains(&formula.cell) {
            carried_on.push(Line {
                cell: formula.cell.with(axis, moved(formula.cell.along(axis))),
                formula: new_text,
                kind: "carried",
                one: String::new(),
                many: String::new(),
            });
        }
    }
    let carried_on = say(carried_on, axis == Axis::Col);
    let notes = unreadable
        .into_iter()
        .filter(|cell| cell.along(axis) != at)
        .map(|cell| unreadable_note(cell.with(axis, moved(cell.along(axis)))))
        .collect();

    let removed = match axis {
        Axis::Row => {
            let start = rows[at][0].start;
            let end = rows.get(at + 1).map_or(chars.len(), |row| row[0].start);
            edits.push((start..end, String::new()));
            let removed: String = chars[start..end].iter().collect();
            removed.trim_end_matches(['\r', '\n']).to_string()
        }
        Axis::Col => {
            let mut held = Vec::new();
            for fields in &rows {
                let Some(field) = fields.get(at) else {
                    continue;
                };
                let span = if at > 0 {
                    fields[at - 1].end..field.end
                } else if let Some(next) = fields.get(1) {
                    field.start..next.start
                } else {
                    field.start..field.end
                };
                edits.push((span, String::new()));
                if !field.text.trim().is_empty() {
                    held.push(field.text.trim().to_string());
                }
            }
            column_held(&held)
        }
    };

    Ok(Deleted {
        text: apply(text, chars, edits),
        changed,
        removed,
        carried_on,
        notes,
    })
}

/// A column's filled cells, the first few of them if there are many.
fn column_held(cells: &[String]) -> String {
    const SHOWN: usize = 6;
    if cells.is_empty() {
        return "no filled cells".into();
    }
    let mut s = cells[..cells.len().min(SHOWN)].join(", ");
    if cells.len() > SHOWN {
        s.push_str(&format!(" and {} more", cells.len() - SHOWN));
    }
    s
}

/// Notes on a formula, now `formula` in `cell`, after a new row or column
/// went in at `at`.
fn notes_for(formula: &str, cell: CellRef, was: &Formula, axis: Axis, at: usize) -> Vec<Line> {
    let new = format!("the new {} {}", axis.word(), axis.name(at));
    let (before, after, from) = sides(axis);
    let was_at = was.cell.along(axis);
    let mut lines: Vec<Line> = Vec::new();
    let mut line = |kind, one: String, many: String| {
        if lines.iter().any(|l| l.kind == kind) {
            return;
        }
        lines.push(Line {
            cell,
            formula: formula.to_string(),
            kind,
            one,
            many,
        });
    };
    for reference in &was.refs {
        match reference {
            Reference::Range(a, b) => {
                let (a, b) = (a.cell.along(axis), b.cell.along(axis));
                let (first, last) = (a.min(b), a.max(b));
                // A range along one row or column can't grow, and a running
                // total that ends on its own row is left alone.
                if first == last {
                } else if last + 1 == at && was_at != last {
                    line(
                        "stops",
                        format!("stops just {before} {new}, so it doesn't include it"),
                        format!("stop just {before} {new}, so they don't include it"),
                    );
                } else if first == at {
                    line(
                        "starts",
                        format!("starts just {after} {new}, so it doesn't include it"),
                        format!("start just {after} {new}, so they don't include it"),
                    );
                }
            }
            // Such as a running balance, which now skips the new row.
            Reference::Cell(w) if was_at == at && w.cell.along(axis) + 1 == at => {
                line(
                    "still",
                    format!("still uses {}, {from} {new}", w.cell),
                    format!("still use {} and the cells below it, {from} {new}", w.cell),
                );
            }
            Reference::Cell(_) => {}
        }
    }
    lines
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

#[cfg(test)]
mod tests {
    use super::{Deleted, Inserted};
    use crate::formula::Axis;

    fn insert_row(text: &str, at: usize) -> Result<Inserted, String> {
        super::insert(text, Axis::Row, at)
    }

    fn delete_row(text: &str, at: usize) -> Result<Deleted, String> {
        super::delete(text, Axis::Row, at)
    }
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

    const ROLL: &str = "Plot,Tenant,Rent,Deposit,Due,Paid,Owing\n\
                        \"1\",Ana,£42.00,£20.00,=C2+D2,£62.00,=E2-F2\n\
                        3A,Cat,£21.00,£10.00,=C3+D3,£31.00,=E3-F3\n\
                        3B,Fay,£21.00,£10.00,=C4+D4,,=E4-F4\n\
                        \n\
                        Total,,=SUM(C2:C4),=SUM(D2:D4),=SUM(E2:E4),=SUM(F2:F4),=SUM(G2:G4)\n\
                        Share,,\"=SUM(C2:D2)/SUM(C6:D6)\",=$G$6/$C$6\n";

    fn insert_col(text: &str, col: &str) -> Result<Inserted, String> {
        let at = crate::formula::CellRef::parse(&format!("{col}1"))
            .unwrap()
            .col;
        super::insert(text, Axis::Col, at)
    }

    fn delete_col(text: &str, col: &str) -> Result<Deleted, String> {
        let at = crate::formula::CellRef::parse(&format!("{col}1"))
            .unwrap()
            .col;
        super::delete(text, Axis::Col, at)
    }

    #[test]
    fn a_new_column_moves_the_formulas_to_its_right() {
        let inserted = insert_col(ROLL, "E").unwrap();
        assert_eq!(
            inserted.text,
            "Plot,Tenant,Rent,Deposit,,Due,Paid,Owing\n\
             \"1\",Ana,£42.00,£20.00,,=C2+D2,£62.00,=F2-G2\n\
             3A,Cat,£21.00,£10.00,,=C3+D3,£31.00,=F3-G3\n\
             3B,Fay,£21.00,£10.00,,=C4+D4,,=F4-G4\n\
             \n\
             Total,,=SUM(C2:C4),=SUM(D2:D4),,=SUM(F2:F4),=SUM(G2:G4),=SUM(H2:H4)\n\
             Share,,\"=SUM(C2:D2)/SUM(C6:D6)\",=$H$6/$C$6\n"
        );
        assert_eq!(inserted.changed, 7);
        assert_eq!(
            inserted.notes,
            [
                "C7: =SUM(C2:D2)/SUM(C6:D6) stops just left of the new column E, \
                 so it doesn't include it",
                "F2:F4: =C2+D2, and the same down to F4, still use D2 and the cells below it, \
                 to the left of the new column E",
            ]
        );
        // A range the new column lands inside grows.
        assert_eq!(
            insert_col(ROLL, "D").unwrap().text.lines().nth(6),
            Some("Share,,\"=SUM(C2:E2)/SUM(C6:E6)\",,=$H$6/$C$6")
        );
    }

    /// Every cell works out the same after the new column goes in, one
    /// column further right if it was at or after it, and the new column
    /// is blank.
    fn assert_same_values_across(before: &str, at: usize) {
        let after = super::insert(before, Axis::Col, at).unwrap().text;
        let old = Sheet::from_csv(before).evaluate_on(0);
        let new = Sheet::from_csv(&after).evaluate_on(0);
        let get = |grid: &[Vec<Value>], r: usize, c: usize| {
            grid.get(r)
                .and_then(|row| row.get(c))
                .cloned()
                .unwrap_or(Value::Empty)
        };
        for (r, values) in old.iter().enumerate() {
            for (c, value) in values.iter().enumerate() {
                let moved = if c >= at { c + 1 } else { c };
                assert_eq!(&get(&new, r, moved), value, "{r},{c} of {after}");
            }
            assert_eq!(get(&new, r, at), Value::Empty, "{after}");
        }
    }

    #[test]
    fn every_formula_keeps_its_value_wherever_the_column_goes() {
        for at in 0..=7 {
            assert_same_values_across(ROLL, at);
            assert_same_values_across(&ROLL.replace('\n', "\r\n"), at);
        }
        for at in 0..=6 {
            assert_same_values_across(ALLOTMENT, at);
        }
    }

    #[test]
    fn putting_a_column_in_and_taking_it_out_gives_the_sheet_back() {
        for at in 0..7 {
            let inserted = super::insert(ROLL, Axis::Col, at).unwrap().text;
            let deleted = super::delete(&inserted, Axis::Col, at).unwrap();
            assert_eq!(deleted.text, ROLL, "column {at}");
            assert_eq!(deleted.removed, "no filled cells");
        }
    }

    #[test]
    fn a_column_used_elsewhere_is_not_taken_out() {
        assert_eq!(
            delete_col(ROLL, "F").unwrap_err(),
            "3 cells use it:\n  \
             G2:G4: =E2-F2, and the same down to G4, use F2 and the cells below\n\
             Change those formulas so they don't use column F, then take the column out."
        );
        // A fixed column is used too.
        assert_eq!(
            delete_col("1,2,3\n=$C1,=SUM(A1:C1)\n", "C").unwrap_err(),
            "1 cell uses it:\n  A2: =$C1 uses C1\n\
             Change that formula so it doesn't use column C, then take the column out."
        );
    }

    #[test]
    fn ranges_across_a_column_taken_out_shrink() {
        let deleted = delete_col(ROLL, "B").unwrap();
        assert_eq!(
            deleted.text,
            "Plot,Rent,Deposit,Due,Paid,Owing\n\
             \"1\",£42.00,£20.00,=B2+C2,£62.00,=D2-E2\n\
             3A,£21.00,£10.00,=B3+C3,£31.00,=D3-E3\n\
             3B,£21.00,£10.00,=B4+C4,,=D4-E4\n\
             \n\
             Total,=SUM(B2:B4),=SUM(C2:C4),=SUM(D2:D4),=SUM(E2:E4),=SUM(F2:F4)\n\
             Share,\"=SUM(B2:C2)/SUM(B6:C6)\",=$F$6/$B$6\n"
        );
        assert_eq!(deleted.removed, "Tenant, Ana, Cat, Fay");
        // From either end of the range.
        assert_eq!(
            delete_col("=SUM(B1:D1)+SUM(D2:B2)+SUM(D3:F3),b,c,d,e\n", "D")
                .unwrap()
                .text,
            "=SUM(B1:C1)+SUM(C2:B2)+SUM(D3:E3),b,c,e\n"
        );
    }

    #[test]
    fn a_running_total_across_carries_on_from_the_column_to_the_left() {
        let text = "Month,Jan,Feb,Mar\nSpent,10,20,30\nSo far,=B2,=B3+C2,=C3+D2\n";
        let deleted = delete_col(text, "C").unwrap();
        assert_eq!(
            deleted.text,
            "Month,Jan,Mar\nSpent,10,30\nSo far,=B2,=B3+C2\n"
        );
        assert_eq!(deleted.carried_on, ["C3: =B3+C2"]);
        assert_eq!(deleted.removed, "Feb, 20, =B3+C2");
    }

    #[test]
    fn columns_in_every_kind_of_row() {
        // Short rows, blank lines, quoted cells and a cell past Z.
        assert_eq!(
            insert_col("a,b,c\nx\n\n \"q, r\" ,=Z1+A1\n", "A")
                .unwrap()
                .text,
            ",a,b,c\n,x\n,\n, \"q, r\" ,=AA1+B1\n"
        );
        assert_eq!(insert_col("a,b,c\nx\n", "C").unwrap().text, "a,b,,c\nx\n");
        assert_eq!(delete_col("a\n\nb,c\n", "A").unwrap().text, "\n\nc\n");
        assert_eq!(delete_col("a,b,c\nx\n", "C").unwrap().text, "a,b\nx\n");
        assert_eq!(
            insert_col("a,b\n", "D").unwrap_err(),
            "column D is past the end of the sheet, which has 2 columns; \
             the new column can be A to C"
        );
        assert_eq!(
            delete_col("a,b\n", "C").unwrap_err(),
            "there's no column C; the sheet has 2 columns"
        );
        // A quote that doesn't close hides the cells after it.
        let broken = "a,\"b,c\nx,y,z\n";
        assert_eq!(insert_col(broken, "B").unwrap().text, "a,,\"b,c\nx,,y,z\n");
        assert_eq!(delete_col(broken, "A").unwrap().text, "\"b,c\ny,z\n");
        let refused = "a quote in B1 doesn't close, so the cells after it on row 1 can't be \
                       moved; ruled check shows it";
        assert_eq!(insert_col(broken, "C").unwrap_err(), refused);
        assert_eq!(delete_col(broken, "B").unwrap_err(), refused);
    }
}
