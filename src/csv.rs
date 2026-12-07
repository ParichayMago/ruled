//! Reading comma-separated text, with double quotes around fields that
//! contain commas, quotes or line breaks (`"Compost, 2 tonnes"`).
//!
//! To make formulas easy to type by hand, a field that starts with `=` keeps
//! commas that are inside brackets, so `=SUM(A1,A2)` needs no quotes. Strict
//! CSV writers quote such fields anyway, so their files read the same. If a
//! formula's brackets are still open at the end of the line, it ends at its
//! first comma instead, as plain CSV would read it, so one missing `)` can't
//! swallow the rest of the row.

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
    // Where to go back to if the field's brackets never close: the position
    // just after its first comma inside brackets, and the field's length
    // before that comma.
    let mut rewind: Option<(usize, usize)> = None;
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;

    loop {
        let at_line_end = matches!(chars.get(i), None | Some('\n'));
        if at_line_end && depth > 0 && !in_quotes {
            if let Some((resume, len)) = rewind.take() {
                field.truncate(len);
                end_field(&mut field, &mut quoted, &mut row);
                depth = 0;
                i = resume;
                continue;
            }
        }
        let Some(&c) = chars.get(i) else { break };
        i += 1;
        if in_quotes {
            if c == '"' {
                if chars.get(i) == Some(&'"') {
                    i += 1;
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
            ',' if depth > 0 => {
                rewind.get_or_insert((i, field.len()));
                field.push(c);
            }
            ',' => {
                rewind = None;
                end_field(&mut field, &mut quoted, &mut row);
            }
            '\r' if chars.get(i) == Some(&'\n') => {}
            '\n' => {
                depth = 0;
                rewind = None;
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
    }

    #[test]
    fn unclosed_bracket_does_not_swallow_the_row() {
        assert_eq!(
            parse("Total,=SUM(D2:D13,=SUM(E2:E13),=ROUND(F2, 2),=D14-E14\nb\n"),
            vec![
                vec![
                    "Total",
                    "=SUM(D2:D13",
                    "=SUM(E2:E13)",
                    "=ROUND(F2, 2)",
                    "=D14-E14"
                ],
                vec!["b"],
            ]
        );
        // A broken formula at the end of the file, and two on one line.
        assert_eq!(parse("=SUM(A1,2"), vec![vec!["=SUM(A1", "2"]]);
        assert_eq!(
            parse("=MAX(A1,=MIN(B1,x\n"),
            vec![vec!["=MAX(A1", "=MIN(B1", "x"]]
        );
        // A quoted field after the broken formula is read again from its start.
        assert_eq!(
            parse("=SUM(A1,\"Compost, 2 tonnes\",3\r\n"),
            vec![vec!["=SUM(A1", "Compost, 2 tonnes", "3"]]
        );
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
