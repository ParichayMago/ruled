mod criteria;
mod csv;
mod date;
mod decimal;
mod fill;
mod formula;
mod layout;
mod render;
mod set;
mod sheet;
mod write;

use std::io::{self, Read, Write};
use std::process::ExitCode;

const USAGE: &str = "\
ruled: a spreadsheet that lives in a plain text file

Usage: ruled [--width N] [--today DATE] FILE.csv
                                    work out the sheet and print it as a grid
       ruled [--width N] [--today DATE] -
                                    read the sheet from standard input
       ruled check [FILE.csv...]    list broken cells in each sheet
       ruled set FILE.csv CELL VALUE
                                    put a value or formula in one cell
       ruled insert FILE.csv ROW|COLUMN
                                    add a blank row or column, moving formulas
                                    to follow
       ruled fill [--right] FILE.csv CELLS...
                                    copy formulas down from the cells above,
                                    or right from the cells on the left
       ruled delete FILE.csv ROW|COLUMN
                                    take out a row or column, closing up the
                                    formulas

ruled check works out each sheet without printing it, lists every cell
whose formula went wrong, and exits with status 1 if there are any (or a
sheet can't be read), so it can stop a git commit. With no file names it
checks every .csv file in the current folder.

ruled set rents.csv H13 £53.50 puts £53.50 in cell H13, leaving the rest
of the file as it was, then shows row 13 worked out under the headings in
row 1, and other cells whose values changed, such as totals. A formula
that can't be read is refused. Put a formula in quotes, as in '=B13-C13',
because brackets and some signs mean something to the shell. An empty
value, '', empties the cell.

ruled insert rents.csv 5 puts a blank row 5 in the file, moving the old
row 5 and those below it down one. Formulas are changed to use the same
cells as before, so =B5-C5 becomes =B6-C6, and a range the new row lands
inside grows to cover it: =SUM(D2:D9) becomes =SUM(D2:D10). The rest of
the file is left as it was. It also points out formulas that may need a
look, such as a total that stops just above the new row. With - for the
file, it reads standard input and writes the new sheet to standard output.
With a column letter in place of the row number, ruled insert rents.csv E
puts in a blank column E the same way: =E2-D2 becomes =F2-D2, and
=SUM(B2:F2) grows to =SUM(B2:G2).

ruled fill rents.csv F6 copies the formula in F5 into F6 with its row
numbers moved down, so =D5+E5 becomes =D6+E6. A $ keeps a row number as it
is: =B5/B$12 becomes =B6/B$12. ruled fill rents.csv F6:F20 fills down a
stretch of a column, and ruled fill rents.csv 6 copies every formula in
row 5 into row 6. Only blank cells and formulas are filled, so figures
you've typed are never written over. - works as it does for insert.
--right copies from the cell on the left instead, with the column letters
following: ruled fill --right budget.csv C8:C9 copies =SUM(B2:B7) in B8
into C8 as =SUM(C2:C7). A column letter, as in ruled fill budget.csv C,
copies every formula in column B into column C.

ruled delete rents.csv 7 takes out row 7, moving the rows below it up one
and their formulas with them, so =B8-C8 becomes =B7-C7 and =SUM(D2:D9)
shrinks to =SUM(D2:D8). A formula filled down a column, such as a running
balance, carries on from the row above the one taken out: =F7+D8-E8 on
row 8 becomes =F6+D7-E7 on row 7. If any other cell uses a cell in row 7,
it lists those cells and changes nothing, so you can fix them first. It
shows what the row held, so you can check it was the right one. - works
as it does for insert. ruled delete rents.csv E takes out column E the
same way.

In a terminal the grid fits the window: long words are shortened with …,
and if that isn't enough the columns are printed in parts, one under
another. --width N fits it to N characters instead; --width 0 never
shortens anything. Output to a file or pipe is not shortened unless
--width is given.

--today 2026-10-15 works the sheet out as if that were today's date, for
TODAY() in formulas. Without it, TODAY() is the date on this computer.

The file is comma-separated text. Each cell holds a number (38.50), money
(£42.00), a percentage (5%), a date (2026-10-01), words (Seed potatoes) or
a formula starting with = (=D2+E2, =SUM(D2:D9)).
Put double quotes around a cell that contains a comma: \"Compost, 2 tonnes\".
Quotes also make a number into a label: \"3\" lines up with 3A, not with 25.

Formulas can use + - * / ^, comparisons (= <> < <= > >=), brackets, words
in quotes (\"owes\"), cell references like D2, ranges like D2:D9, and the
functions SUM, AVERAGE, MIN, MAX, COUNT, ROUND, ABS, IF, SUMIF, COUNTIF and
TODAY.
";

struct Options {
    path: String,
    /// `Some(0)` means no limit.
    width: Option<usize>,
    /// The date to use for `TODAY()`, if not the computer's.
    today: Option<i64>,
}

enum Parsed {
    Show(Options),
    Check(Vec<String>),
    /// A sheet and the row or column to put in, counted from zero.
    Insert(String, formula::Axis, usize),
    /// A sheet and the row or column to take out, counted from zero.
    Delete(String, formula::Axis, usize),
    /// A sheet, a cell and what to put in it.
    Set(String, formula::CellRef, String),
    /// A sheet and the cells to fill from the cells above them.
    Fill(String, Vec<fill::Target>, formula::Axis),
    Help,
}

const SET_NEEDS: &str =
    "set needs a sheet, a cell and what to put in it, such as: ruled set rents.csv H13 £53.50";

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Parsed, String> {
    let mut args = args.into_iter().peekable();
    if args.peek().map(String::as_str) == Some("check") {
        args.next();
        let mut paths = Vec::new();
        for arg in args {
            match arg.as_str() {
                "-h" | "--help" => return Ok(Parsed::Help),
                "-" => paths.push(arg),
                _ if arg.starts_with('-') => return Err(format!("unknown option {arg}")),
                _ => paths.push(arg),
            }
        }
        return Ok(Parsed::Check(paths));
    }
    let command = args.peek().cloned();
    if command.as_deref() == Some("set") {
        args.next();
        let rest: Vec<String> = args.collect();
        if matches!(rest.first().map(String::as_str), Some("-h" | "--help")) {
            return Ok(Parsed::Help);
        }
        let [path, cell, value @ ..] = rest.as_slice() else {
            return Err(SET_NEEDS.into());
        };
        if value.is_empty() {
            return Err(SET_NEEDS.into());
        }
        let cell =
            formula::CellRef::parse(cell).ok_or(format!("'{cell}' isn't a cell such as H13"))?;
        return Ok(Parsed::Set(path.clone(), cell, value.join(" ")));
    }
    if matches!(command.as_deref(), Some("insert" | "fill" | "delete")) {
        args.next();
        let mut plain = Vec::new();
        let mut right = false;
        for arg in args {
            match arg.as_str() {
                "-h" | "--help" => return Ok(Parsed::Help),
                "--right" if command.as_deref() == Some("fill") => right = true,
                "-" => plain.push(arg),
                _ if arg.starts_with('-') => return Err(format!("unknown option {arg}")),
                _ => plain.push(arg),
            }
        }
        if command.as_deref() == Some("fill") {
            if plain.len() < 2 {
                return Err(
                    "fill needs a sheet and the cells to fill, such as: ruled fill rents.csv F6"
                        .into(),
                );
            }
            let path = plain.remove(0);
            let targets: Vec<fill::Target> = plain
                .iter()
                .map(|t| {
                    fill::Target::parse(t).ok_or(format!(
                        "'{t}' isn't a cell such as F6, a stretch such as F6:F20, a row \
                         number or a column letter"
                    ))
                })
                .collect::<Result<_, _>>()?;
            // A column letter can only be filled from the left.
            let right = right || targets.iter().any(|t| matches!(t, fill::Target::Column(_)));
            let axis = if right {
                formula::Axis::Col
            } else {
                formula::Axis::Row
            };
            return Ok(Parsed::Fill(path, targets, axis));
        }
        let (name, doing) = match command.as_deref() {
            Some("insert") => ("insert", "insert"),
            _ => ("delete", "take out"),
        };
        let [path, which] = <[String; 2]>::try_from(plain).map_err(|_| {
            format!(
                "{name} needs a sheet and a row number or column letter, \
                 such as: ruled {name} rents.csv 5"
            )
        })?;
        let (axis, at) = row_or_column(&which).ok_or(format!(
            "the row or column to {doing} must be a row number from 1 or a column \
             letter such as E, not '{which}'"
        ))?;
        return Ok(if name == "insert" {
            Parsed::Insert(path, axis, at)
        } else {
            Parsed::Delete(path, axis, at)
        });
    }
    let mut path = None;
    let mut width = None;
    let mut today = None;
    while let Some(arg) = args.next() {
        if matches!(arg.as_str(), "-h" | "--help") {
            return Ok(Parsed::Help);
        }
        let mut value_of = |name: &str, needs: &str| -> Result<Option<String>, String> {
            if arg == name {
                let value = args.next().ok_or(format!("{name} needs {needs}"))?;
                Ok(Some(value))
            } else {
                Ok(arg.strip_prefix(&format!("{name}=")).map(String::from))
            }
        };
        if let Some(value) = value_of("--width", "a number")? {
            let n = value
                .parse()
                .map_err(|_| format!("--width needs a number, not '{value}'"))?;
            width = Some(n);
        } else if let Some(value) = value_of("--today", "a date such as 2026-10-15")? {
            let day = date::parse(&value).ok_or(format!(
                "--today needs a date such as 2026-10-15, not '{value}'"
            ))?;
            today = Some(day);
        } else if arg.starts_with('-') && arg != "-" {
            return Err(format!("unknown option {arg}"));
        } else if path.replace(arg).is_some() {
            return Err(
                "give just one sheet to show (to check several: ruled check FILE...)".into(),
            );
        }
    }
    let path = path.ok_or("which sheet? give a file name, or - for standard input")?;
    Ok(Parsed::Show(Options { path, width, today }))
}

/// Reads a row number such as `5` or column letters such as `E`, giving
/// which it is and the row or column counted from zero.
fn row_or_column(s: &str) -> Option<(formula::Axis, usize)> {
    if s.chars().all(|c| c.is_ascii_digit()) {
        let row = s.parse::<usize>().ok()?.checked_sub(1)?;
        return Some((formula::Axis::Row, row));
    }
    let cell = formula::CellRef::parse(&format!("{s}1"))?;
    s.chars()
        .all(|c| c.is_ascii_alphabetic())
        .then_some((formula::Axis::Col, cell.col))
}

fn read_sheet(path: &str) -> io::Result<String> {
    if path == "-" {
        let mut text = String::new();
        io::stdin().read_to_string(&mut text)?;
        Ok(text)
    } else {
        std::fs::read_to_string(path)
    }
}

/// The `.csv` files in the current folder, sorted by name.
fn sheets_here() -> io::Result<Vec<String>> {
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(".")? {
        let path = entry?.path();
        let is_csv = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("csv"));
        if is_csv && path.is_file() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                paths.push(name.to_string());
            }
        }
    }
    paths.sort();
    Ok(paths)
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn check(mut paths: Vec<String>) -> ExitCode {
    if paths.is_empty() {
        paths = match sheets_here() {
            Ok(paths) if !paths.is_empty() => paths,
            Ok(_) => {
                eprintln!("ruled: there are no .csv files in this folder to check");
                return ExitCode::from(2);
            }
            Err(e) => {
                eprintln!("ruled: can't list this folder: {e}");
                return ExitCode::from(2);
            }
        };
    }

    let mut out = String::new();
    let (mut broken_cells, mut broken_sheets, mut unreadable) = (0, 0, 0);
    for path in &paths {
        let text = match read_sheet(path) {
            Ok(text) => text,
            Err(e) => {
                out.push_str(&format!("{path}: can't read it: {e}\n"));
                unreadable += 1;
                continue;
            }
        };
        let problems = render::problems(&sheet::Sheet::from_csv(&text).evaluate());
        for problem in &problems {
            out.push_str(&format!("{path}: {problem}\n"));
        }
        if !problems.is_empty() {
            broken_cells += problems.len();
            broken_sheets += 1;
        }
    }

    let checked = count(paths.len(), "sheet", "sheets");
    if broken_cells == 0 {
        out.push_str(&format!("Checked {checked}: no broken cells."));
    } else {
        out.push_str(&format!(
            "Checked {checked}: {} in {}.",
            count(broken_cells, "broken cell", "broken cells"),
            count(broken_sheets, "sheet", "sheets"),
        ));
    }
    if unreadable > 0 {
        out.push_str(&format!(
            " {} couldn't be read.",
            count(unreadable, "sheet", "sheets")
        ));
    }
    out.push('\n');
    let _ = io::stdout().write_all(out.as_bytes());

    if broken_cells > 0 || unreadable > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Reads a sheet, changes it with `change`, and writes it back. `change`
/// is given the text and a name for the sheet, and gives the new text and a
/// report. For `-` the new sheet goes to standard output and the report to
/// standard error; otherwise the report goes to standard output.
fn edit_sheet(
    path: &str,
    change: impl FnOnce(&str, &str) -> Result<(String, String), String>,
) -> ExitCode {
    let text = match read_sheet(path) {
        Ok(text) => text,
        Err(e) => {
            eprintln!("ruled: can't read {path}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let name = if path == "-" { "the sheet" } else { path };
    let (new_text, report) = match change(&text, name) {
        Ok(changed) => changed,
        Err(message) => {
            eprintln!("ruled: {message}");
            return ExitCode::FAILURE;
        }
    };
    if path == "-" {
        let _ = io::stdout().write_all(new_text.as_bytes());
        eprint!("{report}");
    } else {
        if let Err(e) = std::fs::write(path, &new_text) {
            eprintln!("ruled: can't write {path}: {e}");
            return ExitCode::FAILURE;
        }
        let _ = io::stdout().write_all(report.as_bytes());
    }
    ExitCode::SUCCESS
}

fn insert(path: &str, axis: formula::Axis, at: usize) -> ExitCode {
    let word = axis.word();
    edit_sheet(path, |text, name| {
        let inserted = layout::insert(text, axis, at)
            .map_err(|message| format!("can't insert a {word} in {name}: {message}"))?;
        let mut report = format!(
            "Added a blank {word} {} to {}; {} changed to follow.\n",
            axis.name(at),
            name,
            count(inserted.changed, "formula", "formulas"),
        );
        if !inserted.notes.is_empty() {
            report.push_str("Worth a look:\n");
            for note in &inserted.notes {
                report.push_str(&format!("  {note}\n"));
            }
        }
        Ok((inserted.text, report))
    })
}

fn delete(path: &str, axis: formula::Axis, at: usize) -> ExitCode {
    let (word, which) = (axis.word(), axis.name(at));
    edit_sheet(path, |text, name| {
        let deleted = layout::delete(text, axis, at)
            .map_err(|message| format!("can't take out {word} {which} of {name}: {message}"))?;
        let mut report = format!(
            "Took out {word} {which} of {name}; {} changed to follow. It held:\n  {}\n",
            count(deleted.changed, "formula", "formulas"),
            deleted.removed,
        );
        if !deleted.carried_on.is_empty() {
            report.push_str(match axis {
                formula::Axis::Row => "Carried on from the row above the one taken out:\n",
                formula::Axis::Col => {
                    "Carried on from the column to the left of the one taken out:\n"
                }
            });
            for formula in &deleted.carried_on {
                report.push_str(&format!("  {formula}\n"));
            }
        }
        if !deleted.notes.is_empty() {
            report.push_str("Worth a look:\n");
            for note in &deleted.notes {
                report.push_str(&format!("  {note}\n"));
            }
        }
        Ok((deleted.text, report))
    })
}

fn fill(path: &str, targets: &[fill::Target], axis: formula::Axis) -> ExitCode {
    edit_sheet(path, |text, name| {
        let filled = fill::fill(text, targets, axis)
            .map_err(|message| format!("can't fill {name}: {message}"))?;
        let mut report = format!(
            "Filled {} in {name} from the formulas {}",
            count(filled.filled, "cell", "cells"),
            match axis {
                formula::Axis::Row => "above them",
                formula::Axis::Col => "to their left",
            }
        );
        if filled.replaced > 0 {
            report.push_str(&format!(
                ", replacing {} that {} there",
                count(filled.replaced, "formula", "formulas"),
                if filled.replaced == 1 { "was" } else { "were" }
            ));
        }
        report.push_str(".\n");
        Ok((filled.text, report))
    })
}

fn set(path: &str, cell: formula::CellRef, value: &str) -> ExitCode {
    // The report goes to standard error when the sheet goes to standard
    // output, and isn't fitted to a window there.
    let max_width = if path == "-" { None } else { terminal_width() };
    edit_sheet(path, |text, name| {
        let done = set::set(text, cell, value)
            .map_err(|message| format!("can't set {cell} in {name}: {message}"))?;
        let was = if done.was.is_empty() {
            "it was blank".to_string()
        } else {
            format!("it was {}", done.was)
        };
        if done.text == text {
            let held = if done.was.is_empty() {
                "nothing"
            } else {
                &done.was
            };
            return Ok((
                done.text,
                format!("{cell} in {name} already holds {held}; nothing changed.\n"),
            ));
        }
        let mut report = if value.trim().is_empty() {
            format!("Emptied {cell} in {name} ({was}).\n")
        } else {
            format!("Set {cell} in {name} to {} ({was}).\n", value.trim())
        };

        let today = date::today();
        let before = sheet::Sheet::from_csv(text).evaluate_on(today);
        let after = sheet::Sheet::from_csv(&done.text).evaluate_on(today);
        let shown: Vec<usize> = if cell.row == 0 {
            vec![0]
        } else {
            vec![0, cell.row]
        };
        report.push_str(&render::rows(&after, &shown, max_width));
        for problem in render::problems(&after) {
            let at = problem.split(':').next().and_then(formula::CellRef::parse);
            if at.is_some_and(|at| at.row == cell.row) {
                report.push_str(&format!("{problem}\n"));
            }
        }

        // Other cells worked out from it, such as totals.
        let get = |grid: &[Vec<sheet::Value>], row: usize, col: usize| {
            let value = grid.get(row).and_then(|r| r.get(col));
            let shown = value.map(render::value).unwrap_or_default();
            if shown.is_empty() {
                "blank".to_string()
            } else {
                shown
            }
        };
        let mut changed = Vec::new();
        for row in (0..after.len()).filter(|&r| r != cell.row) {
            let cols = after[row].len().max(before.get(row).map_or(0, Vec::len));
            for col in 0..cols {
                let (old, new) = (get(&before, row, col), get(&after, row, col));
                if old != new {
                    changed.push(format!(
                        "  {}: {old} → {new}",
                        formula::CellRef { col, row }
                    ));
                }
            }
        }
        const SHOWN: usize = 5;
        if !changed.is_empty() {
            report.push_str("Also changed:\n");
            for line in changed.iter().take(SHOWN) {
                report.push_str(&format!("{line}\n"));
            }
            if changed.len() > SHOWN {
                report.push_str(&format!("  and {} more\n", changed.len() - SHOWN));
            }
        }
        Ok((done.text, report))
    })
}

/// The width of the terminal standard output goes to, if it is one.
fn terminal_width() -> Option<usize> {
    use std::io::IsTerminal;
    if !io::stdout().is_terminal() {
        return None;
    }
    window_columns().or_else(|| std::env::var("COLUMNS").ok()?.parse().ok())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn window_columns() -> Option<usize> {
    use std::ffi::{c_int, c_ulong};

    #[repr(C)]
    #[derive(Default)]
    struct WinSize {
        rows: u16,
        cols: u16,
        x_pixels: u16,
        y_pixels: u16,
    }
    extern "C" {
        fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    }
    #[cfg(target_os = "linux")]
    const TIOCGWINSZ: c_ulong = 0x5413;
    #[cfg(target_os = "macos")]
    const TIOCGWINSZ: c_ulong = 0x4008_7468;

    let mut size = WinSize::default();
    // SAFETY: TIOCGWINSZ only writes a `struct winsize` through the pointer.
    let ok = unsafe { ioctl(1, TIOCGWINSZ, &mut size as *mut WinSize) } == 0;
    (ok && size.cols > 0).then_some(size.cols as usize)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn window_columns() -> Option<usize> {
    None
}

fn main() -> ExitCode {
    let options = match parse_args(std::env::args().skip(1)) {
        Ok(Parsed::Show(options)) => options,
        Ok(Parsed::Check(paths)) => return check(paths),
        Ok(Parsed::Insert(path, axis, at)) => return insert(&path, axis, at),
        Ok(Parsed::Fill(path, targets, axis)) => return fill(&path, &targets, axis),
        Ok(Parsed::Set(path, cell, value)) => return set(&path, cell, &value),
        Ok(Parsed::Delete(path, axis, at)) => return delete(&path, axis, at),
        Ok(Parsed::Help) => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(message) => {
            eprintln!("ruled: {message}\n");
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let path = &options.path;
    let max_width = match options.width {
        Some(0) => None,
        Some(n) => Some(n),
        None => terminal_width(),
    };

    let text = match read_sheet(path) {
        Ok(text) => text,
        Err(e) => {
            eprintln!("ruled: can't read {path}: {e}");
            return ExitCode::FAILURE;
        }
    };

    let today = options.today.unwrap_or_else(date::today);
    let values = sheet::Sheet::from_csv(&text).evaluate_on(today);
    // Ignore write errors such as a closed pipe (`ruled accounts.csv | head`).
    let _ = io::stdout().write_all(render::grid(&values, max_width).as_bytes());
    for problem in render::problems(&values) {
        eprintln!("{problem}");
    }
    ExitCode::SUCCESS
}
