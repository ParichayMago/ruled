//! Reading comma-separated text, with double quotes around fields that
//! contain commas, quotes or line breaks (`"Compost, 2 tonnes"`).
//!
//! To make formulas easy to type by hand, a field that starts with `=` keeps
//! commas that are inside brackets, so `=SUM(A1,A2)` needs no quotes. Strict
//! CSV writers quote such fields anyway, so their files read the same.

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Field {
    pub text: String,
    /// Whether the field was written in double quotes.
    pub quoted: bool,
}

/// Splits CSV text into rows of fields. Every line of the file is a row,
/// including blank ones, so row numbers match line numbers.
pub fn parse(text: &str) -> Vec<Vec<Field>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut in_quotes = false;
    fn end_field(field: &mut String, quoted: &mut bool, row: &mut Vec<Field>) {
        row.push(Field {
            text: std::mem::take(field),
            quoted: std::mem::take(quoted),
        });
    }
    // How many brackets are open in an unquoted formula field.
    let mut depth = 0usize;
    let mut chars = text.chars().peekable();

    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
            continue;
        }
        let in_formula = field.trim_start().starts_with('=');
        match c {
            '"' if field.trim().is_empty() => {
                field.clear();
                in_quotes = true;
                quoted = true;
            }
            '(' if in_formula => {
                depth += 1;
                field.push(c);
            }
            ')' if in_formula => {
                depth = depth.saturating_sub(1);
                field.push(c);
            }
            ',' if depth > 0 => field.push(c),
            ',' => end_field(&mut field, &mut quoted, &mut row),
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' => {
                depth = 0;
                end_field(&mut field, &mut quoted, &mut row);
                rows.push(std::mem::take(&mut row));
            }
            _ => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() || quoted {
        end_field(&mut field, &mut quoted, &mut row);
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::Field;

    /// Just the text of each field.
    fn parse(text: &str) -> Vec<Vec<String>> {
        super::parse(text)
            .into_iter()
            .map(|row| row.into_iter().map(|f| f.text).collect())
            .collect()
    }

    #[test]
    fn remembers_which_fields_were_quoted() {
        let field = |text: &str, quoted| Field {
            text: text.into(),
            quoted,
        };
        assert_eq!(
            super::parse("1,\"1\", \"2A\" ,\"\",\n\"x\""),
            vec![
                vec![
                    field("1", false),
                    field("1", true),
                    field("2A ", true),
                    field("", true),
                    field("", false)
                ],
                vec![field("x", true)],
            ]
        );
    }

    #[test]
    fn plain_fields() {
        assert_eq!(parse("a,b\n1,2\n"), vec![vec!["a", "b"], vec!["1", "2"]]);
    }

    #[test]
    fn no_trailing_newline_and_crlf() {
        assert_eq!(parse("a,b\r\n1,2"), vec![vec!["a", "b"], vec!["1", "2"]]);
    }

    #[test]
    fn quoted_fields() {
        assert_eq!(
            parse("\"Compost, 2 tonnes\",\"say \"\"hi\"\"\",\"=SUM(A1,A2)\"\n"),
            vec![vec!["Compost, 2 tonnes", "say \"hi\"", "=SUM(A1,A2)"]]
        );
    }

    #[test]
    fn commas_inside_formula_brackets() {
        assert_eq!(
            parse("=SUM(A1,MAX(B1,2)),x, =ROUND(C1, 2),=A1,B1\n"),
            vec![vec![
                "=SUM(A1,MAX(B1,2))",
                "x",
                " =ROUND(C1, 2)",
                "=A1",
                "B1"
            ]]
        );
        // An unclosed bracket doesn't swallow the following lines.
        assert_eq!(parse("=SUM(A1,2\nb\n"), vec![vec!["=SUM(A1,2"], vec!["b"]]);
    }

    #[test]
    fn quote_mid_field_is_kept() {
        assert_eq!(parse("6\" pots,b\n"), vec![vec!["6\" pots", "b"]]);
    }

    #[test]
    fn blank_lines_keep_row_numbers() {
        assert_eq!(parse("a\n\nb\n"), vec![vec!["a"], vec![""], vec!["b"]]);
    }

    #[test]
    fn empty_fields_and_byte_order_mark() {
        assert_eq!(parse("\u{feff}a,,\n"), vec![vec!["a", "", ""]]);
        assert!(parse("").is_empty());
    }
}
