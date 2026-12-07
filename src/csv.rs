//! Reading comma-separated text, with double quotes around fields that
//! contain commas, quotes or line breaks (`"Compost, 2 tonnes"`).
//!
//! To make formulas easy to type by hand, a field that starts with `=` keeps
//! commas that are inside brackets or inside the formula's own quoted words,
//! so `=SUM(A1,A2)` and `=IF(D3>0,"owes, late","paid")` need no quotes.
//! Strict CSV writers quote such fields anyway, doubling the quotes inside,
//! so their files read the same. If a formula's brackets or quotes are still
//! open at the end of the line, it ends at its first comma instead, as plain
//! CSV would read it, so one missing `)` or `"` can't swallow the rest of the
//! row.
//!
//! A quote that opens a field must close at the end of that field, just
//! before a comma or the end of a line. One that doesn't, either because it
//! never closes or because the next quote is somewhere in the middle of a
//! later cell, is taken to be a missing closing quote: the rest of its line
//! becomes one broken field, and reading carries on at the next line, so the
//! rows after it are kept.

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Field {
    pub text: String,
    /// Whether the field was written in double quotes.
    pub quoted: bool,
    /// Why the field couldn't be read. Such a field is always the last in
    /// its row, because the rest of the line is lost.
    pub problem: Option<String>,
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
            problem: None,
        });
    }
    // The line being read, counting from 1.
    let mut line = 1;
    // The position just after the quote that opened the current quoted
    // field, and its line.
    let mut quote_start = (0, 0);
    // How many brackets are open in an unquoted formula field, and whether
    // it's inside the formula's quoted words.
    let mut depth = 0usize;
    let mut in_words = false;
    // Where to go back to if the field's brackets or quotes never close: the
    // position just after its first comma inside them, and the field's
    // length before that comma.
    let mut rewind: Option<(usize, usize)> = None;
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;

    loop {
        let at_line_end = matches!(chars.get(i), None | Some('\n'));
        if at_line_end && (depth > 0 || in_words) && !in_quotes {
            in_words = false;
            if let Some((resume, len)) = rewind.take() {
                field.truncate(len);
                end_field(&mut field, &mut quoted, &mut row);
                depth = 0;
                i = resume;
                continue;
            }
        }
        let closes_properly = |after: usize| {
            let rest = chars[after..].iter().find(|c| !matches!(c, ' ' | '\t'));
            matches!(rest, None | Some(',' | '\n' | '\r'))
        };
        let unclosed = match (in_quotes, chars.get(i)) {
            (true, None) => true,
            (true, Some('"')) => chars.get(i + 1) != Some(&'"') && !closes_properly(i + 1),
            _ => false,
        };
        if unclosed {
            let (start, quote_line) = quote_start;
            let end = chars[start..]
                .iter()
                .position(|&c| c == '\n')
                .map_or(chars.len(), |n| start + n);
            let text: String = chars[start..end].iter().collect();
            let text = text.trim_end_matches('\r').to_string();
            let shown: String = text.chars().take(20).collect();
            let more = if text.chars().count() > 20 { "…" } else { "" };
            let problem = format!(
                "the quote before '{shown}{more}' on line {quote_line} has no closing quote"
            );
            row.push(Field {
                text,
                quoted: true,
                problem: Some(problem),
            });
            rows.push(std::mem::take(&mut row));
            field.clear();
            (in_quotes, quoted) = (false, false);
            i = (end + 1).min(chars.len());
            line = quote_line + 1;
            continue;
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
                if c == '\n' {
                    line += 1;
                }
                field.push(c);
            }
            continue;
        }
        let in_formula = field.trim_start().starts_with('=');
        if in_words && !matches!(c, '\r' | '\n') {
            if c == '"' {
                in_words = false;
            } else if c == ',' {
                rewind.get_or_insert((i, field.len()));
            }
            field.push(c);
            continue;
        }
        match c {
            '"' if in_formula => {
                in_words = true;
                field.push(c);
            }
            '"' if field.trim().is_empty() => {
                field.clear();
                in_quotes = true;
                quoted = true;
                quote_start = (i, line);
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
                line += 1;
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
            problem: None,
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

    /// The problem for each field that has one, with its row and column.
    fn problems(text: &str) -> Vec<(usize, usize, String)> {
        let mut out = Vec::new();
        for (r, row) in super::parse(text).into_iter().enumerate() {
            for (c, field) in row.into_iter().enumerate() {
                if let Some(p) = field.problem {
                    out.push((r, c, p));
                }
            }
        }
        out
    }

    #[test]
    fn quote_that_pairs_with_a_later_cell_is_caught() {
        let text = "Date,Item,Spend\n\
            02-03,\"Seed order, Kings,38.50\n\
            03-15,Water bill,62.18\n\
            05-02,\"Compost, 2 tonnes\",90\n";
        assert_eq!(
            parse(text),
            vec![
                vec!["Date", "Item", "Spend"],
                vec!["02-03", "Seed order, Kings,38.50"],
                vec!["03-15", "Water bill", "62.18"],
                vec!["05-02", "Compost, 2 tonnes", "90"],
            ]
        );
        assert_eq!(
            problems(text),
            vec![(
                1,
                1,
                "the quote before 'Seed order, Kings,38…' on line 2 has no closing quote".into()
            )]
        );
    }

    #[test]
    fn quote_that_never_closes_is_caught() {
        let text = "a,b\n1,\"Seeds\r\n2,3\r\n";
        assert_eq!(
            parse(text),
            vec![vec!["a", "b"], vec!["1", "Seeds"], vec!["2", "3"]]
        );
        assert_eq!(
            problems(text),
            vec![(
                1,
                1,
                "the quote before 'Seeds' on line 2 has no closing quote".into()
            )]
        );
        assert_eq!(
            problems("x,\"")[0].2,
            "the quote before '' on line 1 has no closing quote"
        );
    }

    #[test]
    fn line_numbers_count_line_breaks_inside_quotes() {
        let text = "\"Note\nover two lines\",1\n\"oops,2\n";
        assert_eq!(parse(text)[0], vec!["Note\nover two lines", "1"]);
        assert_eq!(problems(text)[0].0, 1);
        assert!(problems(text)[0]
            .2
            .ends_with("on line 3 has no closing quote"));
    }

    #[test]
    fn properly_closed_quotes_are_not_problems() {
        let text = "\"a\" ,\"b \"\"c\"\"\",\"\",\"multi\nline\"\n6\" pots,\"x\"";
        assert!(problems(text).is_empty(), "{:?}", problems(text));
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
    fn commas_and_brackets_inside_a_formula_s_words() {
        assert_eq!(
            parse(
                "=IF(D3>0,\"owes\",\"paid\"),=IF(A1,\"a, b :)\",\"say \"\"hi\"\"\"),=\"x,y\",z\n"
            ),
            vec![vec![
                "=IF(D3>0,\"owes\",\"paid\")",
                "=IF(A1,\"a, b :)\",\"say \"\"hi\"\"\")",
                "=\"x,y\"",
                "z"
            ]]
        );
        // Written by a strict CSV writer.
        assert_eq!(
            parse("\"=IF(D3>0,\"\"owes\"\",\"\"paid\"\")\",x\n"),
            vec![vec!["=IF(D3>0,\"owes\",\"paid\")", "x"]]
        );
        // Words that never close end the formula at its first comma, and
        // the quote is reported as not closing. The next lines are kept.
        let text = "=IF(D3>0,\"owes,paid)\n=\"a,b\nc\n";
        assert_eq!(
            parse(text),
            vec![vec!["=IF(D3>0", "owes,paid)"], vec!["=\"a", "b"], vec!["c"]]
        );
        assert_eq!(problems(text).len(), 1);
        assert_eq!(problems(text)[0].0, 0);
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
