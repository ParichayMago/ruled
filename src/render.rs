//! Printing worked-out values as a lined-up grid.

use crate::date;
use crate::decimal;
use crate::formula::{column_name, CellRef};
use crate::sheet::{round, Value};

/// Shows a number as the shortest decimal that reads back as it, so
/// 12345678.91 isn't shown as the nearby binary value it's stored as. Numbers
/// that need more than ten decimal places are rounded to ten, so
/// floating-point noise such as 0.1 + 0.2 = 0.30000000000000004 shows as 0.3.
pub fn format_number(n: f64) -> String {
    if n.abs() >= 1e16 {
        return format!("{n:e}");
    }
    let shortest = format!("{n}");
    let s = match shortest.split_once('.') {
        Some((_, fraction)) if fraction.len() > 10 => {
            let rounded = format!("{n:.10}");
            rounded
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_string()
        }
        _ => shortest,
    };
    if s == "-0" {
        "0".into()
    } else {
        s
    }
}

/// Shows an amount of money in pounds and pence, such as £53.50 or -£5.00.
pub fn format_money(n: f64) -> String {
    // Past about £10 trillion an f64 can't hold pence, so there's nothing to round.
    let pounds = if n.abs() < 1e13 {
        round(n.abs(), 2.0)
    } else {
        n.abs()
    };
    let pounds = format!("{pounds:.2}");
    if n < 0.0 && pounds != "0.00" {
        format!("-£{pounds}")
    } else {
        format!("£{pounds}")
    }
}

/// Shows a fraction as a percentage: 0.4983124212 as 49.8%. Percentages
/// with up to two decimal places, such as a rate of 2.25%, are shown in full;
/// others are rounded to one place.
pub fn format_percent(n: f64) -> String {
    let percent = decimal::mul(n, 100.0);
    let s = format_number(percent);
    let places = s.split_once('.').map_or(0, |(_, fraction)| fraction.len());
    if places <= 2 {
        format!("{s}%")
    } else {
        format!("{}%", format_number(round(percent, 1.0)))
    }
}

enum Shown {
    Text(String),
    /// Lines up on the left like words, but is never shortened.
    Date(String),
    Number {
        whole: String,
        fraction: String,
    },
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
        Value::Bool(b) => Shown::Text(if *b { "TRUE" } else { "FALSE" }.into()),
        Value::Number(n) => shown_number(format_number(*n)),
        Value::Money(n) => shown_number(format_money(*n)),
        Value::Percent(n) => shown_number(format_percent(*n)),
        Value::Date(days) => Shown::Date(date::format(*days)),
    }
}

/// Splits at the decimal point, or where it would be, so `5%` lines up with
/// `49.8%`.
fn shown_number(s: String) -> Shown {
    let split = s.find('.').unwrap_or(s.trim_end_matches('%').len());
    Shown::Number {
        whole: s[..split].into(),
        fraction: s[split..].into(),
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
/// numbers and column A.
pub fn grid(values: &[Vec<Value>], max_width: Option<usize>) -> String {
    let labels: Vec<usize> = (1..=values.len()).collect();
    lay_out(values, &labels, max_width)
}

/// Like [`grid`], but only the rows listed, counted from zero, each with
/// its own row number.
pub fn rows(values: &[Vec<Value>], which: &[usize], max_width: Option<usize>) -> String {
    let picked: Vec<Vec<Value>> = which
        .iter()
        .map(|&r| values.get(r).cloned().unwrap_or_default())
        .collect();
    let labels: Vec<usize> = which.iter().map(|r| r + 1).collect();
    lay_out(&picked, &labels, max_width)
}

/// How a value is shown in a cell, such as `£53.50` or `#DIV/0!`.
pub fn value(value: &Value) -> String {
    match shown(value) {
        Shown::Text(t) | Shown::Date(t) => t,
        Shown::Number { whole, fraction } => format!("{whole}{fraction}"),
    }
}

/// Lays out `values` with `labels` as their row numbers.
fn lay_out(values: &[Vec<Value>], labels: &[usize], max_width: Option<usize>) -> String {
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
    let mut date_width = vec![0; cols];
    let mut col_width: Vec<usize> = headers.iter().map(|h| width(h)).collect();
    for row in &cells {
        for (c, cell) in row.iter().enumerate() {
            match cell {
                Shown::Text(t) => col_width[c] = col_width[c].max(width(t)),
                Shown::Date(d) => date_width[c] = date_width[c].max(width(d)),
                Shown::Number { whole, fraction } => {
                    whole_width[c] = whole_width[c].max(width(whole));
                    fraction_width[c] = fraction_width[c].max(width(fraction));
                }
            }
        }
    }
    // Numbers and dates are never shortened.
    let number_width: Vec<usize> = (0..cols)
        .map(|c| (whole_width[c] + fraction_width[c]).max(date_width[c]))
        .collect();
    for c in 0..cols {
        col_width[c] = col_width[c].max(number_width[c]);
    }
    let label_width = width(&labels.iter().max().copied().unwrap_or(0).to_string());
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
                    Some(Shown::Date(d)) => d.clone(),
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
            out.push_str(&line(&labels[r].to_string(), part, texts));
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
/// with column A. Word columns too wide for a part are shortened.
fn split(
    label_width: usize,
    col_width: &mut [usize],
    number_width: &[usize],
    max: usize,
) -> Vec<Vec<usize>> {
    let cols = col_width.len();
    let repeat_first = cols > 1;
    if repeat_first {
        // Column A is what tells the rows apart, so it goes in every part,
        // with its long labels shortened to keep it to about a third.
        let cap = (max / 3)
            .saturating_sub(label_width + 3)
            .max(MIN_TEXT_WIDTH);
        col_width[0] = col_width[0].min(cap).max(number_width[0]);
    }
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
        assert_eq!(format_number(120.0), "120");
        assert_eq!(format_number(12345678.91), "12345678.91");
        assert_eq!(format_number(1234567890123.45), "1234567890123.45");
        assert_eq!(format_number(-9999999999999.99), "-9999999999999.99");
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
    fn money_formatting() {
        assert_eq!(format_money(53.5), "£53.50");
        assert_eq!(format_money(42.0), "£42.00");
        assert_eq!(format_money(-5.0), "-£5.00");
        assert_eq!(format_money(2.675), "£2.68");
        assert_eq!(format_money(100.0 / 3.0), "£33.33");
        assert_eq!(format_money(-0.001), "£0.00");
        assert_eq!(format_money(9_999_999_999_999.99), "£9999999999999.99");
        assert_eq!(format_money(1e15), "£1000000000000000.00");
    }

    #[test]
    fn percent_formatting() {
        assert_eq!(format_percent(0.4983124212), "49.8%");
        assert_eq!(format_percent(0.05), "5%");
        assert_eq!(format_percent(0.0225), "2.25%");
        assert_eq!(format_percent(0.125), "12.5%");
        assert_eq!(format_percent(1.0 / 3.0), "33.3%");
        assert_eq!(format_percent(0.12049), "12%");
        assert_eq!(format_percent(0.99999), "100%");
        assert_eq!(format_percent(-0.0001234), "0%");
        assert_eq!(format_percent(-0.07), "-7%");
        assert_eq!(format_percent(2.0), "200%");
    }

    #[test]
    fn shares_line_up_on_the_decimal_point() {
        let values = Sheet::from_csv(
            "Line,Quarter,Share\nRent,£168.00,=B2/B4\nSeeds,£30.50,=B3/B4\nTotal,=SUM(B2:B3),=B4/B4\nRate,5%,=B4*B5\n",
        )
        .evaluate();
        let expected = [
            "  │ A     │ B       │ C",
            "──┼───────┼─────────┼───────",
            "1 │ Line  │ Quarter │ Share",
            "2 │ Rent  │ £168.00 │  84.6%",
            "3 │ Seeds │  £30.50 │  15.4%",
            "4 │ Total │ £198.50 │ 100%",
            "5 │ Rate  │    5%   │  £9.93",
            "",
        ]
        .join("\n");
        assert_eq!(grid(&values, None), expected);
    }

    #[test]
    fn plain_numbers_show_as_a_percentage_times_100_percent() {
        let values = Sheet::from_csv("1187,2382,=A1/B1,=A1/B1*100%\n").evaluate();
        let shown: Vec<String> = values[0][2..]
            .iter()
            .map(|v| match shown(v) {
                Shown::Number { whole, fraction } => whole + &fraction,
                Shown::Text(t) | Shown::Date(t) => t,
            })
            .collect();
        assert_eq!(shown, ["0.4983207389", "49.8%"]);
    }

    #[test]
    fn money_lines_up_with_numbers() {
        let values = Sheet::from_csv(
            "Rent,Paid,Due
£42.00,£21.00,=A2-B2
£11.5,£0,=A3-B3
=SUM(A2:A3),1.25,=C2-C3
",
        )
        .evaluate();
        let expected = [
            "  │ A      │ B      │ C",
            "──┼────────┼────────┼───────",
            "1 │ Rent   │ Paid   │ Due",
            "2 │ £42.00 │ £21.00 │ £21.00",
            "3 │ £11.50 │  £0.00 │ £11.50",
            "4 │ £53.50 │   1.25 │  £9.50",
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
    fn column_a_with_long_labels_is_shortened_and_repeated_in_every_part() {
        let csv = "Plot,Tenant,Address,Phone,Email,Notes,Due,Paid,Owing\n\
            \"1\",Alexandra Featherstonehaugh,14 Orchard Close,01632 960001,alex@example.org,Paid by standing order,25,25,=G2-H2\n\
            2A,J. Okafor,3 The Rise,01632 960002,jo@example.org,Gate key returned late,12.5,10,=G3-H3\n\
            Half plots at half rent,,,,,,=G3,=H3,=I3\n";
        let out = grid(&Sheet::from_csv(csv).evaluate(), Some(80));
        assert!(widest_line(&out) <= 80, "{out}");
        let parts: Vec<&str> = out.split("\n\n").collect();
        assert!(parts.len() > 1, "{out}");
        for part in &parts {
            let lines: Vec<&str> = part.lines().collect();
            assert!(
                lines[0].starts_with("  │ A                      │ "),
                "{part}"
            );
            assert!(
                lines[3].starts_with("2 │ 1                      │ "),
                "{part}"
            );
            assert!(
                lines[5].starts_with("4 │ Half plots at half re… │ "),
                "{part}"
            );
        }
        let last = parts.last().unwrap();
        assert!(last.contains("│ Owing"), "{last}");
        assert!(last.contains("3 │ 2A                     │ "), "{last}");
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
