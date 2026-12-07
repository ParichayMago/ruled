//! The tests in `SUMIF` and `COUNTIF`, such as `"half"`, `">0"` or `"<>paid"`.

use crate::formula::Cmp;
use crate::sheet::{compare, typed_value, Value};

pub struct Criterion {
    cmp: Cmp,
    target: Value,
    /// Set when the target is words with `*` or `?` in them.
    pattern: Option<Vec<Part>>,
}

#[derive(PartialEq)]
enum Part {
    /// `*`: any run of characters, including none.
    Any,
    /// `?`: any one character.
    One,
    /// A character to match, ignoring capitals. `~*`, `~?` and `~~` stand
    /// for the character after the `~`.
    Char(char),
}

impl Criterion {
    /// A test given as words, like `">0"`, is a comparison and what it
    /// compares with, read the way a cell would be, so `">£20"` compares
    /// with money and `"half"` with the word half. Any other value, such as
    /// `0` or a cell holding a date, means equal to it.
    pub fn new(value: Value) -> Criterion {
        let Value::Text(text) = value else {
            return Criterion {
                cmp: Cmp::Eq,
                target: value,
                pattern: None,
            };
        };
        let (cmp, rest) = [
            ("<=", Cmp::Le),
            (">=", Cmp::Ge),
            ("<>", Cmp::Ne),
            ("<", Cmp::Lt),
            (">", Cmp::Gt),
            ("=", Cmp::Eq),
        ]
        .into_iter()
        .find_map(|(op, cmp)| text.strip_prefix(op).map(|rest| (cmp, rest)))
        .unwrap_or((Cmp::Eq, &text));
        let target = typed_value(rest);
        let pattern = match &target {
            Value::Text(words)
                if matches!(cmp, Cmp::Eq | Cmp::Ne) && words.contains(['*', '?', '~']) =>
            {
                Some(parts(&words.to_lowercase()))
            }
            _ => None,
        };
        Criterion {
            cmp,
            target,
            pattern,
        }
    }

    /// Whether a cell passes. Comparisons work as in formulas, except that
    /// things that can't be compared, such as words against `">0"`, just
    /// don't pass, and a blank cell only passes `""`, `"="` or a `<>` test.
    pub fn matches(&self, value: &Value) -> bool {
        if let Some(pattern) = &self.pattern {
            let fits = match value {
                Value::Text(t) => fits(pattern, &t.to_lowercase().chars().collect::<Vec<_>>()),
                _ => false,
            };
            return fits == (self.cmp == Cmp::Eq);
        }
        let blank = matches!(value, Value::Empty);
        match (blank, &self.target) {
            (true, Value::Empty) => self.cmp == Cmp::Eq,
            (_, Value::Empty) | (true, _) => self.cmp == Cmp::Ne,
            _ => matches!(
                compare(self.cmp, value, &self.target),
                Ok(Value::Bool(true))
            ),
        }
    }
}

fn parts(pattern: &str) -> Vec<Part> {
    let mut out = Vec::new();
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        out.push(match c {
            '*' => Part::Any,
            '?' => Part::One,
            '~' => Part::Char(chars.next().unwrap_or('~')),
            c => Part::Char(c),
        });
    }
    out
}

/// Whether all of `text` fits the pattern. On a mismatch after a `*`, the
/// `*` takes one more character and matching carries on from there.
fn fits(pattern: &[Part], text: &[char]) -> bool {
    let (mut p, mut t) = (0, 0);
    let mut last_star: Option<(usize, usize)> = None;
    while t < text.len() {
        match pattern.get(p) {
            Some(Part::One) => (p, t) = (p + 1, t + 1),
            Some(Part::Char(c)) if *c == text[t] => (p, t) = (p + 1, t + 1),
            Some(Part::Any) => {
                last_star = Some((p, t));
                p += 1;
            }
            _ => match last_star {
                Some((star, from)) => {
                    last_star = Some((star, from + 1));
                    (p, t) = (star + 1, from + 1);
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|part| *part == Part::Any)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test(criterion: &str) -> Criterion {
        Criterion::new(Value::Text(criterion.into()))
    }

    fn passes(criterion: &str, values: &[Value]) -> Vec<bool> {
        let c = test(criterion);
        values.iter().map(|v| c.matches(v)).collect()
    }

    #[test]
    fn comparisons() {
        let values = [
            Value::Number(-1.0),
            Value::Number(0.0),
            Value::Money(21.0),
            Value::Text("owes".into()),
            Value::Empty,
        ];
        assert_eq!(passes(">0", &values), [false, false, true, false, false]);
        assert_eq!(passes(">=0", &values), [false, true, true, false, false]);
        assert_eq!(passes("<=0", &values), [true, true, false, false, false]);
        assert_eq!(passes("<>0", &values), [true, false, true, true, true]);
        assert_eq!(passes("0", &values), [false, true, false, false, false]);
        assert_eq!(passes(">£20", &values), [false, false, true, false, false]);
        assert_eq!(passes("OWES", &values), [false, false, false, true, false]);
        assert_eq!(passes("<>owes", &values), [true, true, true, false, true]);
        assert_eq!(passes("", &values), [false, false, false, false, true]);
        assert_eq!(passes("=", &values), [false, false, false, false, true]);
        assert_eq!(passes("<>", &values), [true, true, true, true, false]);
        assert_eq!(passes("> 0 ", &values), [false, false, true, false, false]);
    }

    #[test]
    fn values_that_are_not_words_mean_equal() {
        let c = Criterion::new(Value::Money(21.0));
        assert!(c.matches(&Value::Money(21.0)));
        assert!(c.matches(&Value::Number(21.0)));
        assert!(!c.matches(&Value::Text("21".into())));
        let blank = Criterion::new(Value::Empty);
        assert!(blank.matches(&Value::Empty));
        assert!(!blank.matches(&Value::Number(0.0)));
    }

    #[test]
    fn dates() {
        let due = crate::date::parse("2026-10-01").unwrap();
        let values = [Value::Date(due - 1), Value::Date(due), Value::Date(due + 1)];
        assert_eq!(passes(">2026-10-01", &values), [false, false, true]);
        assert_eq!(passes("2026-10-01", &values), [false, true, false]);
        assert_eq!(passes(">0", &values), [false, false, false]);
    }

    #[test]
    fn wildcards() {
        let words: Vec<Value> = ["half", "Half plot", "full", "behalf", "h?lf", "a*b", ""]
            .iter()
            .map(|w| Value::Text(w.to_string()))
            .collect();
        assert_eq!(
            passes("half*", &words),
            [true, true, false, false, false, false, false]
        );
        assert_eq!(
            passes("*half*", &words),
            [true, true, false, true, false, false, false]
        );
        assert_eq!(
            passes("h?lf", &words),
            [true, false, false, false, true, false, false]
        );
        assert_eq!(
            passes("h~?lf", &words),
            [false, false, false, false, true, false, false]
        );
        assert_eq!(
            passes("a~*b", &words),
            [false, false, false, false, false, true, false]
        );
        assert_eq!(
            passes("<>half*", &words),
            [false, false, true, true, true, true, true]
        );
        assert_eq!(passes("*", &words), [true; 7]);
        assert!(!test("half*").matches(&Value::Number(1.0)));
        assert!(test("*a*a*a").matches(&Value::Text("banana a".into())));
        assert!(!test("*a*a*z").matches(&Value::Text("banana a".into())));
    }
}
