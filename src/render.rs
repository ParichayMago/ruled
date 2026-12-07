//! Printing worked-out values as a lined-up grid.

use crate::formula::{column_name, CellRef};
use crate::sheet::Value;

/// Shows a number with at most ten decimal places and no trailing zeros, so
/// floating-point noise such as 0.1 + 0.2 = 0.30000000000000004 shows as 0.3.
pub fn format_number(n: f64) -> String {
    if n.abs() >= 1e16 {
        return format!("{n:e}");
    }
    let s = format!("{n:.10}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".into()
    } else {
        s.into()
    }
}

enum Shown {
    Text(String),
    Number { whole: String, fraction: String },
}

fn width(s: &str) -> usize {
    s.chars().count()
}

fn shown(value: &Value) -> Shown {
    match value {
        Value::Empty => Shown::Text(String::new()),
        // Line breaks and tabs inside a cell would break the grid.
        Value::Text(t) => Shown::Text(t.replace(['\n', '\r', '\t'], " ")),
        Value::Error(e) => Shown::Text(e.kind.code().into()),
        Value::Number(n) => {
            let s = format_number(*n);
            let split = s.find('.').unwrap_or(s.len());
            Shown::Number {
                whole: s[..split].into(),
                fraction: s[split..].into(),
            }
        }
    }
}

/// Word columns aren't shortened below this many characters to fit the
/// width; past that point the grid is split into parts instead.
const MIN_TEXT_WIDTH: usize = 10;

fn truncate(s: &str, w: usize) -> String {
    if width(s) <= w {
        s.to_string()
    } else {
        let mut cut: String = s.chars().take(w.saturating_sub(1)).collect();
        cut.push('…');
        cut
    }
}

/// Lays out values with column letters across the top and row numbers down
/// the side. Words line up on the left; numbers line up on their decimal
/// point.
///
/// With a `max_width`, every line fits within it. Long words are shortened
/// with `…` first; numbers never are. If that isn't enough, the columns are
/// split into parts printed one under another, each repeating the row
/// numbers and, when it's narrow enough, column A.
pub fn grid(values: &[Vec<Value>], max_width: Option<usize>) -> String {
    let cols = values.iter().map(Vec::len).max().unwrap_or(0);
    if cols == 0 {
        return String::new();
    }
    let cells: Vec<Vec<Shown>> = values
        .iter()
        .map(|row| row.iter().map(shown).collect())
        .collect();

    let headers: Vec<String> = (0..cols).map(column_name).collect();
    let mut whole_width = vec![0; cols];
    let mut fraction_width = vec![0; cols];
    let mut col_width: Vec<usize> = headers.iter().map(|h| width(h)).collect();
    for row in &cells {
        for (c, cell) in row.iter().enumerate() {
            match cell {
                Shown::Text(t) => col_width[c] = col_width[c].max(width(t)),
                Shown::Number { whole, fraction } => {
                    whole_width[c] = whole_width[c].max(width(whole));
                    fraction_width[c] = fraction_width[c].max(width(fraction));
                }
            }
        }
    }
    let number_width: Vec<usize> = (0..cols)
        .map(|c| whole_width[c] + fraction_width[c])
        .collect();
    for c in 0..cols {
        col_width[c] = col_width[c].max(number_width[c]);
    }
    let label_width = width(&values.len().to_string());
    let all: Vec<usize> = (0..cols).collect();

    let parts = match max_width {
        Some(max) if line_width(label_width, &all, &col_width) > max => {
            let floor: Vec<usize> = (0..cols)
                .map(|c| {
                    let header = width(&headers[c]);
                    col_width[c]
                        .min(MIN_TEXT_WIDTH)
                        .max(header)
                        .max(number_width[c])
                })
                .collect();
            match shrink(label_width, &col_width, &floor, max) {
                Some(widths) => {
                    col_width = widths;
                    vec![all]
                }
                None => split(label_width, &mut col_width, &number_width, max),
            }
        }
        _ => vec![all],
    };

    let line = |label: &str, part: &[usize], texts: Vec<String>| {
        let padded: Vec<String> = part
            .iter()
            .zip(&texts)
            .map(|(&c, t)| format!("{t:<w$}", w = col_width[c]))
            .collect();
        let text = format!("{label:>label_width$} │ {}", padded.join(" │ "));
        format!("{}\n", text.trim_end())
    };

    let mut out = String::new();
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(&line(
            "",
            part,
            part.iter().map(|&c| headers[c].clone()).collect(),
        ));
        // The last segment is one shorter so the rule is as wide as the rows.
        let rule: Vec<String> = part.iter().map(|&c| "─".repeat(col_width[c] + 2)).collect();
        let rule = format!("{}┼{}", "─".repeat(label_width + 1), rule.join("┼"));
        out.push_str(&rule[..rule.len() - '─'.len_utf8()]);
        out.push('\n');

        for (r, row) in cells.iter().enumerate() {
            let texts = part
                .iter()
                .map(|&c| match row.get(c) {
                    None => String::new(),
                    Some(Shown::Text(t)) => truncate(t, col_width[c]),
                    Some(Shown::Number { whole, fraction }) => {
                        let number = format!(
                            "{whole:>a$}{fraction:<b$}",
                            a = whole_width[c],
                            b = fraction_width[c]
                        );
                        format!("{number:>w$}", w = col_width[c])
                    }
                })
                .collect();
            out.push_str(&line(&(r + 1).to_string(), part, texts));
        }
    }
    out
}

/// How wide a line showing `part` is: the row numbers, then ` │ ` before
/// each column.
fn line_width(label_width: usize, part: &[usize], col_width: &[usize]) -> usize {
    label_width + part.iter().map(|&c| col_width[c] + 3).sum::<usize>()
}

/// Narrows the widest columns a character at a time, never below `floor`,
/// until all of them fit in `max`. `None` if they can't.
fn shrink(
    label_width: usize,
    natural: &[usize],
    floor: &[usize],
    max: usize,
) -> Option<Vec<usize>> {
    let all: Vec<usize> = (0..natural.len()).collect();
    let mut widths = natural.to_vec();
    let mut excess = line_width(label_width, &all, &widths).checked_sub(max)?;
    while excess > 0 {
        let widest = (0..widths.len())
            .filter(|&c| widths[c] > floor[c])
            .max_by_key(|&c| widths[c])?;
        widths[widest] -= 1;
        excess -= 1;
    }
    Some(widths)
}

/// Groups columns into parts that each fit in `max`, starting every part
/// with column A when it takes up no more than a third of the width. Word
/// columns too wide for a part on their own are shortened.
fn split(
    label_width: usize,
    col_width: &mut [usize],
    number_width: &[usize],
    max: usize,
) -> Vec<Vec<usize>> {
    let cols = col_width.len();
    let repeat_first = cols > 1 && label_width + col_width[0] + 3 <= max / 3;
    let lead: Vec<usize> = if repeat_first { vec![0] } else { vec![] };
    let base = line_width(label_width, &lead, col_width);
    let room = max.saturating_sub(base + 3).max(1);

    let mut parts = Vec::new();
    let mut part = lead.clone();
    for c in lead.len()..cols {
        col_width[c] = col_width[c].min(room).max(number_width[c]);
        if part.len() > lead.len()
            && line_width(label_width, &part, col_width) + col_width[c] + 3 > max
        {
            parts.push(std::mem::replace(&mut part, lead.clone()));
        }
        part.push(c);
    }
    parts.push(part);
    parts
}

/// One line for each cell whose own formula went wrong, saying why.
pub fn problems(values: &[Vec<Value>]) -> Vec<String> {
    let mut out = Vec::new();
    for (row, cells) in values.iter().enumerate() {
        for (col, value) in cells.iter().enumerate() {
            let here = CellRef { col, row };
            if let Value::Error(e) = value {
                if e.origin == Some(here) {
                    out.push(format!("{here}: {} {}", e.kind.code(), e.message));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sheet::Sheet;

    #[test]
    fn number_formatting() {
        assert_eq!(format_number(12.0), "12");
        assert_eq!(format_number(12.5), "12.5");
        assert_eq!(format_number(0.1 + 0.2), "0.3");
        assert_eq!(format_number(0.1 + 0.2 - 0.3), "0");
        assert_eq!(format_number(-0.0), "0");
        assert_eq!(format_number(-38.5), "-38.5");
        assert_eq!(format_number(1.0 / 3.0), "0.3333333333");
        assert_eq!(format_number(1e20), "1e20");
    }

    #[test]
    fn lines_up_words_and_numbers() {
        let values =
            Sheet::from_csv("Item,Cost\nSeed potatoes,38.5\nWater,162.18\nFees,=-B2\n").evaluate();
        let expected = [
            "  │ A             │ B",
            "──┼───────────────┼───────",
            "1 │ Item          │ Cost",
            "2 │ Seed potatoes │  38.5",
            "3 │ Water         │ 162.18",
            "4 │ Fees          │ -38.5",
            "",
        ]
        .join("\n");
        assert_eq!(grid(&values, None), expected);
    }

    #[test]
    fn quoted_plot_numbers_line_up_with_other_labels() {
        let values = Sheet::from_csv("Plot,Rent\n\"1\",25\n2A,12.5\n\"10\",30\n").evaluate();
        let expected = [
            "  │ A    │ B",
            "──┼──────┼─────",
            "1 │ Plot │ Rent",
            "2 │ 1    │ 25",
            "3 │ 2A   │ 12.5",
            "4 │ 10   │ 30",
            "",
        ]
        .join("\n");
        assert_eq!(grid(&values, None), expected);
    }

    #[test]
    fn short_rows_and_errors() {
        let values = Sheet::from_csv("a,b,c\n=1/0\n").evaluate();
        let expected = [
            "  │ A       │ B │ C",
            "──┼─────────┼───┼──",
            "1 │ a       │ b │ c",
            "2 │ #DIV/0! │   │",
            "",
        ]
        .join("\n");
        assert_eq!(grid(&values, None), expected);
        assert_eq!(problems(&values), vec!["A2: #DIV/0! division by zero"]);
    }

    #[test]
    fn empty_sheet() {
        assert_eq!(grid(&[], Some(80)), "");
    }

    fn widest_line(s: &str) -> usize {
        s.lines().map(width).max().unwrap_or(0)
    }

    #[test]
    fn narrow_enough_sheets_are_left_alone() {
        let values = Sheet::from_csv("Item,Cost\nSeed potatoes,38.5\n").evaluate();
        assert_eq!(grid(&values, Some(80)), grid(&values, None));
        assert_eq!(widest_line(&grid(&values, None)), 24);
        assert_eq!(grid(&values, Some(24)), grid(&values, None));
    }

    #[test]
    fn long_words_are_shortened_to_fit() {
        let csv = "Plot,Tenant,Notes,Rent\n\"1\",Alexandra Featherstonehaugh,Paid by standing order every month,25\n2A,J. Okafor,,12.5\n";
        let values = Sheet::from_csv(csv).evaluate();
        let expected = [
            "  │ A    │ B                    │ C                   │ D",
            "──┼──────┼──────────────────────┼─────────────────────┼─────",
            "1 │ Plot │ Tenant               │ Notes               │ Rent",
            "2 │ 1    │ Alexandra Featherst… │ Paid by standing o… │ 25",
            "3 │ 2A   │ J. Okafor            │                     │ 12.5",
            "",
        ]
        .join("\n");
        let out = grid(&values, Some(60));
        assert_eq!(out, expected);
        assert_eq!(widest_line(&out), 60);
    }

    #[test]
    fn many_number_columns_are_split_into_parts() {
        let mut csv = String::from("Plot");
        for month in [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ] {
            csv.push_str(&format!(",{month}"));
        }
        csv.push_str("\n2A");
        for _ in 0..12 {
            csv.push_str(",1012.50");
        }
        csv.push('\n');
        let values = Sheet::from_csv(&csv).evaluate();
        let out = grid(&values, Some(40));
        assert!(widest_line(&out) <= 40, "{out}");
        let parts: Vec<&str> = out.split("\n\n").collect();
        assert_eq!(parts.len(), 4, "{out}");
        for part in &parts {
            // Every part keeps the row numbers and the plot column.
            assert!(part.starts_with("  │ A    │ "), "{part}");
            assert!(part.contains("\n2 │ 2A   │ 1012.5 │"), "{part}");
        }
        assert!(parts[0].starts_with("  │ A    │ B      │ C      │ D\n"));
        assert!(parts[3].starts_with("  │ A    │ K      │ L      │ M\n"));
        // Nothing is cut short.
        assert!(!out.contains('…'));
    }

    #[test]
    fn a_word_column_wider_than_the_window_on_its_own() {
        let note = "x".repeat(100);
        let csv = format!("{note},{note},{note},1\n");
        let out = grid(&Sheet::from_csv(&csv).evaluate(), Some(30));
        assert!(widest_line(&out) <= 30, "{out}");
        assert!(out.contains('…'));
    }
}
