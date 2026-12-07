//! A sheet's cells and working out their values.

use std::collections::HashMap;

use crate::csv;
use crate::decimal;
use crate::formula::{self, CellRef, Expr, Op};

/// What was written in a cell.
#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    Empty,
    Number(f64),
    Text(String),
    Formula {
        source: String,
        parsed: Result<Expr, String>,
    },
    /// A cell the CSV reader couldn't make sense of, or one after it on the
    /// same line.
    Unreadable(CellError),
}

impl Content {
    /// Reads a cell. Quotes make a cell that looks like a number into a
    /// label, such as plot `"3"` next to plot `3A`. Quoted formulas are
    /// still worked out, because CSV writers quote formulas containing commas.
    pub fn from_field(field: &csv::Field) -> Content {
        let quoted = field.quoted;
        let field = field.text.trim();
        if field.is_empty() {
            Content::Empty
        } else if let Some(src) = field.strip_prefix('=') {
            Content::Formula {
                source: field.to_string(),
                parsed: formula::parse(src),
            }
        } else if let Some(n) = parse_number(field).filter(|_| !quoted) {
            Content::Number(n)
        } else {
            Content::Text(field.to_string())
        }
    }
}

/// Accepts plain decimal numbers such as `12`, `-3.5`, `.25` or `1e3`, but
/// not words Rust would also read as numbers, like `inf` or `NaN`.
fn parse_number(s: &str) -> Option<f64> {
    let digits = s.strip_prefix(['-', '+']).unwrap_or(s);
    let (mantissa, exponent) = match digits.find(['e', 'E']) {
        Some(i) => (&digits[..i], Some(&digits[i + 1..])),
        None => (digits, None),
    };
    let mantissa_ok = mantissa.chars().any(|c| c.is_ascii_digit())
        && mantissa.chars().all(|c| c.is_ascii_digit() || c == '.')
        && mantissa.matches('.').count() <= 1;
    let exponent_ok = exponent.is_none_or(|e| {
        let e = e.strip_prefix(['-', '+']).unwrap_or(e);
        !e.is_empty() && e.chars().all(|c| c.is_ascii_digit())
    });
    if mantissa_ok && exponent_ok {
        s.parse().ok().filter(|n: &f64| n.is_finite())
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// The formula couldn't be read.
    Syntax,
    /// Unknown function name.
    Name,
    /// The wrong kind of value, such as text in a sum.
    Value,
    DivZero,
    /// A result too large to represent.
    Num,
    /// A formula that depends on itself.
    Cycle,
    /// A quote in the file that doesn't close.
    Quote,
}

impl ErrorKind {
    pub fn code(self) -> &'static str {
        match self {
            ErrorKind::Syntax => "#ERROR!",
            ErrorKind::Name => "#NAME?",
            ErrorKind::Value => "#VALUE!",
            ErrorKind::DivZero => "#DIV/0!",
            ErrorKind::Num => "#NUM!",
            ErrorKind::Cycle => "#CYCLE!",
            ErrorKind::Quote => "#QUOTE!",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CellError {
    pub kind: ErrorKind,
    pub message: String,
    /// The cell whose formula went wrong. Cells that only pass the error on
    /// from a cell they refer to keep that cell here.
    pub origin: Option<CellRef>,
}

fn error(kind: ErrorKind, message: impl Into<String>) -> CellError {
    CellError {
        kind,
        message: message.into(),
        origin: None,
    }
}

/// A cell's worked-out value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Empty,
    Number(f64),
    Text(String),
    Error(CellError),
}

#[derive(Debug, Clone, Default)]
pub struct Sheet {
    rows: Vec<Vec<Content>>,
    cols: usize,
}

impl Sheet {
    pub fn from_csv(text: &str) -> Sheet {
        let fields = csv::parse(text);
        let cols = fields.iter().map(Vec::len).max().unwrap_or(0);
        let rows = fields
            .iter()
            .enumerate()
            .map(|(row, fields)| {
                let mut cells: Vec<Content> = fields.iter().map(Content::from_field).collect();
                let last = fields.len().saturating_sub(1);
                if let Some(problem) = fields.last().and_then(|f| f.problem.as_ref()) {
                    // The rest of the line went into the broken cell, so the
                    // cells after it are unknown rather than empty.
                    let origin = CellRef { col: last, row };
                    cells[last] = Content::Unreadable(CellError {
                        kind: ErrorKind::Quote,
                        message: problem.clone(),
                        origin: Some(origin),
                    });
                    while cells.len() < cols {
                        cells.push(Content::Unreadable(CellError {
                            kind: ErrorKind::Quote,
                            message: format!("the rest of this line went into {origin}"),
                            origin: Some(origin),
                        }));
                    }
                }
                cells
            })
            .collect();
        Sheet { rows, cols }
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub fn col_count(&self) -> usize {
        self.cols
    }

    pub fn get(&self, cell: CellRef) -> &Content {
        self.rows
            .get(cell.row)
            .and_then(|r| r.get(cell.col))
            .unwrap_or(&Content::Empty)
    }

    /// Works out every cell, giving a grid of `row_count` rows by
    /// `col_count` columns.
    pub fn evaluate(&self) -> Vec<Vec<Value>> {
        let mut eval = Evaluator {
            sheet: self,
            state: HashMap::new(),
        };
        for cell in self.evaluation_order() {
            eval.cell(cell);
        }
        (0..self.row_count())
            .map(|row| {
                (0..self.col_count())
                    .map(|col| eval.cell(CellRef { col, row }))
                    .collect()
            })
            .collect()
    }
}

impl Sheet {
    fn formula(&self, cell: CellRef) -> Option<&Expr> {
        match self.get(cell) {
            Content::Formula {
                parsed: Ok(expr), ..
            } => Some(expr),
            _ => None,
        }
    }

    /// The formula cells that `expr` reads.
    fn dependencies(&self, expr: &Expr, out: &mut Vec<CellRef>) {
        match expr {
            Expr::Number(_) => {}
            Expr::Ref(r) => self.formula_cells_in(*r, *r, out),
            Expr::Range(a, b) => self.formula_cells_in(*a, *b, out),
            Expr::Neg(e) => self.dependencies(e, out),
            Expr::Binary(_, l, r) => {
                self.dependencies(l, out);
                self.dependencies(r, out);
            }
            Expr::Call(_, args) => args.iter().for_each(|a| self.dependencies(a, out)),
        }
    }

    fn formula_cells_in(&self, a: CellRef, b: CellRef, out: &mut Vec<CellRef>) {
        let last_row = a.row.max(b.row).min(self.row_count().saturating_sub(1));
        let last_col = a.col.max(b.col).min(self.col_count().saturating_sub(1));
        for row in a.row.min(b.row)..=last_row {
            for col in a.col.min(b.col)..=last_col {
                let cell = CellRef { col, row };
                if self.formula(cell).is_some() {
                    out.push(cell);
                }
            }
        }
    }

    /// Formula cells ordered so that each comes after the cells it reads,
    /// apart from cells in a cycle. Working them out in this order keeps
    /// recursion shallow, so a long running balance can't overflow the stack.
    fn evaluation_order(&self) -> Vec<CellRef> {
        let mut seen = std::collections::HashSet::new();
        let mut order = Vec::new();
        for row in 0..self.row_count() {
            for col in 0..self.col_count() {
                let start = CellRef { col, row };
                let Some(expr) = self.formula(start) else {
                    continue;
                };
                if !seen.insert(start) {
                    continue;
                }
                let mut deps = Vec::new();
                self.dependencies(expr, &mut deps);
                let mut stack = vec![(start, deps, 0)];
                while let Some((cell, deps, next)) = stack.last_mut() {
                    if let Some(&dep) = deps.get(*next) {
                        *next += 1;
                        if seen.insert(dep) {
                            let mut dep_deps = Vec::new();
                            self.dependencies(self.formula(dep).unwrap(), &mut dep_deps);
                            stack.push((dep, dep_deps, 0));
                        }
                    } else {
                        order.push(*cell);
                        stack.pop();
                    }
                }
            }
        }
        order
    }
}

enum State {
    InProgress,
    Done(Value),
}

struct Evaluator<'a> {
    sheet: &'a Sheet,
    state: HashMap<CellRef, State>,
}

impl Evaluator<'_> {
    fn cell(&mut self, cell: CellRef) -> Value {
        let (source, parsed) = match self.sheet.get(cell) {
            Content::Empty => return Value::Empty,
            Content::Number(n) => return Value::Number(*n),
            Content::Text(t) => return Value::Text(t.clone()),
            Content::Unreadable(e) => return Value::Error(e.clone()),
            Content::Formula { source, parsed } => (source, parsed),
        };
        match self.state.get(&cell) {
            Some(State::Done(v)) => return v.clone(),
            Some(State::InProgress) => {
                return Value::Error(CellError {
                    kind: ErrorKind::Cycle,
                    message: format!("{cell} ({source}) ends up depending on its own value"),
                    origin: Some(cell),
                })
            }
            None => {}
        }
        self.state.insert(cell, State::InProgress);
        let result = match parsed {
            Ok(expr) => self.scalar(expr).map(|v| match v {
                // A formula pointing at an empty cell shows 0, as in other spreadsheets.
                Value::Empty => Value::Number(0.0),
                v => v,
            }),
            Err(msg) => Err(error(
                ErrorKind::Syntax,
                format!("can't read {source}: {msg}"),
            )),
        };
        let value = match result {
            Ok(v) => v,
            Err(mut e) => {
                e.origin.get_or_insert(cell);
                Value::Error(e)
            }
        };
        self.state.insert(cell, State::Done(value.clone()));
        value
    }

    /// Evaluates an expression to a single value; errors come back as `Err`.
    fn scalar(&mut self, expr: &Expr) -> Result<Value, CellError> {
        match expr {
            Expr::Number(n) => Ok(Value::Number(*n)),
            Expr::Ref(r) => match self.cell(*r) {
                Value::Error(e) => Err(e),
                v => Ok(v),
            },
            Expr::Range(a, b) => Err(error(
                ErrorKind::Value,
                format!("the range {a}:{b} needs a function around it, such as SUM({a}:{b})"),
            )),
            Expr::Neg(inner) => Ok(Value::Number(-self.number(inner)?)),
            Expr::Binary(op, l, r) => {
                let (l, r) = (self.number(l)?, self.number(r)?);
                let n = match op {
                    Op::Add => decimal::add(l, r),
                    Op::Sub => decimal::sub(l, r),
                    Op::Mul => decimal::mul(l, r),
                    Op::Div if r == 0.0 => {
                        return Err(error(ErrorKind::DivZero, "division by zero"))
                    }
                    Op::Div => l / r,
                    Op::Pow => l.powf(r),
                };
                finite(n)
            }
            Expr::Call(name, args) => self.call(name, args),
        }
    }

    fn number(&mut self, expr: &Expr) -> Result<f64, CellError> {
        match self.scalar(expr)? {
            Value::Empty => Ok(0.0),
            Value::Number(n) => Ok(n),
            Value::Text(t) => Err(error(
                ErrorKind::Value,
                format!("'{t}' is text, not a number"),
            )),
            Value::Error(e) => Err(e),
        }
    }

    /// The numbers in a function's arguments. Text and empty cells inside
    /// references are skipped, so `SUM(D1:D9)` can include a heading.
    fn numbers(&mut self, args: &[Expr]) -> Result<Vec<f64>, CellError> {
        let mut out = Vec::new();
        for arg in args {
            let (a, b) = match arg {
                Expr::Range(a, b) => (*a, *b),
                Expr::Ref(r) => (*r, *r),
                other => {
                    out.push(self.number(other)?);
                    continue;
                }
            };
            // Cells outside the sheet are empty, so there's no need to visit them.
            let last_row = a
                .row
                .max(b.row)
                .min(self.sheet.row_count().saturating_sub(1));
            let last_col = a
                .col
                .max(b.col)
                .min(self.sheet.col_count().saturating_sub(1));
            for row in a.row.min(b.row)..=last_row {
                for col in a.col.min(b.col)..=last_col {
                    match self.cell(CellRef { col, row }) {
                        Value::Number(n) => out.push(n),
                        Value::Error(e) => return Err(e),
                        Value::Empty | Value::Text(_) => {}
                    }
                }
            }
        }
        Ok(out)
    }

    fn call(&mut self, name: &str, args: &[Expr]) -> Result<Value, CellError> {
        let arity = |range: std::ops::RangeInclusive<usize>, usage: &str| {
            if range.contains(&args.len()) {
                Ok(())
            } else {
                Err(error(
                    ErrorKind::Value,
                    format!("{name} is written {usage}"),
                ))
            }
        };
        let n = match name {
            "SUM" => decimal::sum(&self.numbers(args)?),
            "MIN" => self
                .numbers(args)?
                .into_iter()
                .reduce(f64::min)
                .unwrap_or(0.0),
            "MAX" => self
                .numbers(args)?
                .into_iter()
                .reduce(f64::max)
                .unwrap_or(0.0),
            "COUNT" => self.numbers(args)?.len() as f64,
            "AVERAGE" | "AVG" => {
                let nums = self.numbers(args)?;
                if nums.is_empty() {
                    return Err(error(
                        ErrorKind::DivZero,
                        format!("{name} has no numbers to average"),
                    ));
                }
                decimal::sum(&nums) / nums.len() as f64
            }
            "ABS" => {
                arity(1..=1, "ABS(number)")?;
                self.number(&args[0])?.abs()
            }
            "ROUND" => {
                arity(1..=2, "ROUND(number) or ROUND(number, places)")?;
                let x = self.number(&args[0])?;
                let places = match args.get(1) {
                    Some(p) => self.number(p)?.trunc(),
                    None => 0.0,
                };
                round(x, places)
            }
            _ => {
                return Err(error(
                    ErrorKind::Name,
                    format!("there is no function called {name}"),
                ))
            }
        };
        finite(n)
    }
}

fn finite(n: f64) -> Result<Value, CellError> {
    if n.is_finite() {
        Ok(Value::Number(n))
    } else {
        Err(error(
            ErrorKind::Num,
            "the result is too large or not a real number",
        ))
    }
}

/// Rounds half away from zero. The scaled value is first snapped to nine
/// decimal places so that, say, 2.675 (stored as 2.67499999…) rounds to 2.68.
fn round(x: f64, places: f64) -> f64 {
    let snap = |y: f64| ((y * 1e9).round() / 1e9).round();
    // Dividing by a power of ten written as a whole number keeps results
    // like ROUND(1234, -2) exact.
    if places >= 0.0 {
        let factor = 10f64.powf(places);
        snap(x * factor) / factor
    } else {
        let factor = 10f64.powf(-places);
        snap(x / factor) * factor
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval(csv: &str) -> Vec<Vec<Value>> {
        Sheet::from_csv(csv).evaluate()
    }

    fn num(n: f64) -> Value {
        Value::Number(n)
    }

    fn kind(v: &Value) -> ErrorKind {
        match v {
            Value::Error(e) => e.kind,
            other => panic!("expected an error, got {other:?}"),
        }
    }

    #[test]
    fn reads_numbers_words_and_blanks() {
        let v = eval("12, -3.5 ,Seeds,,2026-01-10,inf\n");
        assert_eq!(
            v[0],
            vec![
                num(12.0),
                num(-3.5),
                Value::Text("Seeds".into()),
                Value::Empty,
                Value::Text("2026-01-10".into()),
                Value::Text("inf".into()),
            ]
        );
    }

    #[test]
    fn quotes_make_numbers_into_labels() {
        let v = eval("\"1\",2A,\" 3 \",\"\",\"=1+1\",=SUM(A1:C1)\n");
        assert_eq!(
            v[0],
            vec![
                Value::Text("1".into()),
                Value::Text("2A".into()),
                Value::Text("3".into()),
                Value::Empty,
                num(2.0),
                num(0.0),
            ]
        );
    }

    #[test]
    fn adds_cells() {
        let v = eval("a,b,c,d,e,f\n,,,10,2.5,=D2+E2\n");
        assert_eq!(v[1][5], num(12.5));
    }

    #[test]
    fn arithmetic() {
        let v = eval("=1+2*3,=(1+2)*3,=2^3^2,=-2^2,=10/4-1,=-(3)\n");
        assert_eq!(
            v[0],
            vec![
                num(7.0),
                num(9.0),
                num(512.0),
                num(4.0),
                num(1.5),
                num(-3.0)
            ]
        );
    }

    #[test]
    fn formulas_can_refer_to_later_cells_and_chains() {
        let v = eval("=B1*2,=C1+1,5\n");
        assert_eq!(v[0], vec![num(12.0), num(6.0), num(5.0)]);
    }

    #[test]
    fn empty_cells_count_as_zero() {
        let v = eval("=B1+1,,=B1\n");
        assert_eq!(v[0][0], num(1.0));
        assert_eq!(v[0][2], num(0.0));
    }

    #[test]
    fn functions() {
        let v = eval(
            "Amount\n10\n20\n\n30\n=SUM(A1:A5),=AVERAGE(A2:A5),=MIN(A2:A5),=MAX(A2:A5),=COUNT(A1:A5),=sum(A2,A3,1)\n",
        );
        assert_eq!(
            v[5],
            vec![
                num(60.0),
                num(20.0),
                num(10.0),
                num(30.0),
                num(3.0),
                num(31.0)
            ]
        );
    }

    #[test]
    fn money_adds_up_to_the_penny() {
        let v = eval(
            "150227.88,=A1,=A1\n193721.17,=B1+A2,=C1*1-A2*-1\n82269.65,=B2+A3,=C2+A3\n\
             =SUM(A1:A3),=B3-A3-A2-A1,=AVERAGE(A1:A3)*3\n",
        );
        assert_eq!(v[2][1], num(426218.7));
        assert_eq!(v[2][2], num(426218.7));
        assert_eq!(v[3], vec![num(426218.7), num(0.0), num(426218.7)]);
    }

    #[test]
    fn ranges_can_be_written_backwards_and_past_the_sheet() {
        let v = eval("1,2\n3,4\n=SUM(B2:A1),,=SUM(A1:B9999)\n");
        assert_eq!(v[2], vec![num(10.0), Value::Empty, num(20.0)]);
    }

    #[test]
    fn round_and_abs() {
        let v = eval("=ROUND(2.675,2),=ROUND(-2.5),=ROUND(1234,-2),=ABS(-4)\n");
        assert_eq!(v[0], vec![num(2.68), num(-3.0), num(1200.0), num(4.0)]);
    }

    #[test]
    fn text_shows_through_a_reference() {
        let v = eval("Seeds,=A1\n");
        assert_eq!(v[0][1], Value::Text("Seeds".into()));
    }

    #[test]
    fn errors() {
        let v = eval("Seeds,=A1+1,=1/0,=FOO(1),=1+,=A1:A2,=ABS(1,2),=10^400\n");
        assert_eq!(kind(&v[0][1]), ErrorKind::Value);
        assert_eq!(kind(&v[0][2]), ErrorKind::DivZero);
        assert_eq!(kind(&v[0][3]), ErrorKind::Name);
        assert_eq!(kind(&v[0][4]), ErrorKind::Syntax);
        assert_eq!(kind(&v[0][5]), ErrorKind::Value);
        assert_eq!(kind(&v[0][6]), ErrorKind::Value);
        assert_eq!(kind(&v[0][7]), ErrorKind::Num);
    }

    #[test]
    fn errors_pass_on_and_remember_where_they_started() {
        let v = eval("=1/0,=A1+1,=SUM(A1:B1)\n");
        let origin = CellRef::parse("A1");
        for cell in &v[0] {
            match cell {
                Value::Error(e) => {
                    assert_eq!(e.kind, ErrorKind::DivZero);
                    assert_eq!(e.origin, origin);
                }
                other => panic!("expected an error, got {other:?}"),
            }
        }
    }

    #[test]
    fn a_missing_bracket_only_breaks_its_own_cell() {
        let v = eval("Due,Paid\n25,20\n12.5,12.5\n=SUM(A2:A3,=SUM(B2:B3),=A4-B4\n,,=B4-A4\n");
        assert_eq!(kind(&v[3][0]), ErrorKind::Syntax);
        assert_eq!(v[3][1], num(32.5));
        assert_eq!(kind(&v[3][2]), ErrorKind::Syntax);
        assert_eq!(kind(&v[4][2]), ErrorKind::Syntax);
        let v = eval("Due,Paid\n25,20\n=SUM(A2:A2),=SUM(B2:B2,=B3-A3\n");
        assert_eq!(v[2][0], num(25.0));
        assert_eq!(kind(&v[2][1]), ErrorKind::Syntax);
        assert_eq!(kind(&v[2][2]), ErrorKind::Syntax);
    }

    #[test]
    fn a_missing_quote_breaks_the_rest_of_its_line_only() {
        let v = eval(
            "Item,Spend,Balance\n\
             Fees,-240,=0-B2\n\
             \"Seed order, Kings,38.5,=C2-B3\n\
             Water,62.18,=C3-B4\n\
             \"Compost, 2 tonnes\",90,=C4-B5\n\
             Total,=SUM(B2:B5),=C5\n",
        );
        assert_eq!(v.len(), 6, "every line is still a row");
        let a3 = CellRef { col: 0, row: 2 };
        for cell in &v[2] {
            match cell {
                Value::Error(e) => assert_eq!((e.kind, e.origin), (ErrorKind::Quote, Some(a3))),
                other => panic!("expected an error, got {other:?}"),
            }
        }
        assert_eq!(v[3][1], num(62.18));
        assert_eq!(v[4][0], Value::Text("Compost, 2 tonnes".into()));
        // Figures that depend on the lost cells say so instead of using 0.
        assert_eq!(kind(&v[3][2]), ErrorKind::Quote);
        assert_eq!(kind(&v[5][1]), ErrorKind::Quote);
        assert_eq!(kind(&v[5][2]), ErrorKind::Quote);
    }

    #[test]
    fn a_total_inside_its_own_range_is_a_cycle() {
        let v = eval("1\n2\n=SUM(A1:A3)\n");
        assert_eq!(kind(&v[2][0]), ErrorKind::Cycle);
    }

    #[test]
    fn cycles_are_caught() {
        let v = eval("=B1,=A1,=C1,=A1+1\n");
        for cell in &v[0] {
            assert_eq!(kind(cell), ErrorKind::Cycle);
        }
    }

    #[test]
    fn long_running_balance() {
        let mut csv = String::from("1,=A1\n");
        for row in 2..=5000 {
            csv.push_str(&format!("1,=B{}+A{row}\n", row - 1));
        }
        let v = eval(&csv);
        assert_eq!(v[4999][1], num(5000.0));
    }

    #[test]
    fn long_running_balance_newest_first() {
        let rows = 50_000;
        let mut csv = String::new();
        for row in 1..rows {
            csv.push_str(&format!("1,=B{}+A{row}\n", row + 1));
        }
        csv.push_str(&format!("1,=SUM(A{rows})\n"));
        let v = eval(&csv);
        assert_eq!(v[0][1], num(rows as f64));
    }
}
