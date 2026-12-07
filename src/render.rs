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

/// Lays out values with column letters across the top and row numbers down
/// the side. Words line up on the left; numbers line up on their decimal
/// point.
pub fn grid(values: &[Vec<Value>]) -> String {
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
    for c in 0..cols {
        col_width[c] = col_width[c].max(whole_width[c] + fraction_width[c]);
    }

    let label_width = width(&values.len().to_string());
    let line = |label: &str, texts: Vec<String>| {
        let padded: Vec<String> = texts
            .iter()
            .enumerate()
            .map(|(c, t)| format!("{t:<w$}", w = col_width[c]))
            .collect();
        let text = format!("{label:>label_width$} │ {}", padded.join(" │ "));
        format!("{}\n", text.trim_end())
    };

    let mut out = line("", headers);
    let rule: Vec<String> = col_width.iter().map(|w| "─".repeat(w + 2)).collect();
    out.push_str(&format!(
        "{}┼{}\n",
        "─".repeat(label_width + 1),
        rule.join("┼")
    ));

    for (r, row) in cells.iter().enumerate() {
        let texts = (0..cols)
            .map(|c| match row.get(c) {
                None => String::new(),
                Some(Shown::Text(t)) => t.clone(),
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
        out.push_str(&line(&(r + 1).to_string(), texts));
    }
    out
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
            "──┼───────────────┼────────",
            "1 │ Item          │ Cost",
            "2 │ Seed potatoes │  38.5",
            "3 │ Water         │ 162.18",
            "4 │ Fees          │ -38.5",
            "",
        ]
        .join("\n");
        assert_eq!(grid(&values), expected);
    }

    #[test]
    fn quoted_plot_numbers_line_up_with_other_labels() {
        let values = Sheet::from_csv("Plot,Rent\n\"1\",25\n2A,12.5\n\"10\",30\n").evaluate();
        let expected = [
            "  │ A    │ B",
            "──┼──────┼──────",
            "1 │ Plot │ Rent",
            "2 │ 1    │ 25",
            "3 │ 2A   │ 12.5",
            "4 │ 10   │ 30",
            "",
        ]
        .join("\n");
        assert_eq!(grid(&values), expected);
    }

    #[test]
    fn short_rows_and_errors() {
        let values = Sheet::from_csv("a,b,c\n=1/0\n").evaluate();
        let expected = [
            "  │ A       │ B │ C",
            "──┼─────────┼───┼───",
            "1 │ a       │ b │ c",
            "2 │ #DIV/0! │   │",
            "",
        ]
        .join("\n");
        assert_eq!(grid(&values), expected);
        assert_eq!(problems(&values), vec!["A2: #DIV/0! division by zero"]);
    }

    #[test]
    fn empty_sheet() {
        assert_eq!(grid(&[]), "");
    }
}
