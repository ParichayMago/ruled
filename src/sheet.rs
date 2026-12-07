//! A sheet's cells and working out their values.

use std::collections::HashMap;

use crate::criteria::Criterion;
use crate::csv;
use crate::date;
use crate::decimal;
use crate::formula::{self, CellRef, Cmp, Expr, Op};

/// What was written in a cell.
#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    Empty,
    Number(f64),
    /// An amount written with `£`, such as `£42.00`.
    Money(f64),
    /// A percentage, such as `5%`, kept as the fraction it stands for, 0.05.
    Percent(f64),
    /// A date written as `2026-10-01`, as days since 1970-01-01.
    Date(i64),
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
    /// Amounts with `£` are money even in quotes, which CSV writers put
    /// around `£1,234.56`, and the same goes for percentages and dates.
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
        } else if let Some(n) = parse_money(field) {
            Content::Money(n)
        } else if let Some(n) = parse_percent(field) {
            Content::Percent(n)
        } else if let Some(days) = date::parse(field) {
            Content::Date(days)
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

/// What `s` would be if it were typed into a cell on its own, such as the
/// `0` in the test `">0"`.
pub fn typed_value(s: &str) -> Value {
    let s = s.trim();
    if s.is_empty() {
        Value::Empty
    } else if let Some(n) = parse_money(s) {
        Value::Money(n)
    } else if let Some(n) = parse_percent(s) {
        Value::Percent(n)
    } else if let Some(days) = date::parse(s) {
        Value::Date(days)
    } else if let Some(n) = parse_number(s) {
        Value::Number(n)
    } else {
        Value::Text(s.into())
    }
}

/// Accepts amounts such as `£42`, `£42.00`, `-£5.50`, `£-5.50` or
/// `£1,234.56`.
fn parse_money(s: &str) -> Option<f64> {
    let (minus, s) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s),
    };
    let s = s.strip_prefix('£')?;
    let (minus, s) = match s.strip_prefix('-') {
        Some(rest) if !minus => (true, rest),
        Some(_) => return None,
        None => (minus, s),
    };
    let (whole, fraction) = s.split_once('.').unwrap_or((s, ""));
    let groups: Vec<&str> = whole.split(',').collect();
    let grouped = groups.len() == 1
        || (matches!(groups[0].len(), 1..=3) && groups[1..].iter().all(|g| g.len() == 3));
    let digits = whole.replace(',', "");
    let all_digits = |t: &str| t.chars().all(|c| c.is_ascii_digit());
    if !grouped
        || !all_digits(&digits)
        || !all_digits(fraction)
        || digits.len() + fraction.len() == 0
    {
        return None;
    }
    let n: f64 = format!("0{digits}.{fraction}0").parse().ok()?;
    Some(if minus { -n } else { n }).filter(|n| n.is_finite())
}

/// Accepts percentages such as `5%`, `-2.25%` or `100%`, giving 0.05,
/// -0.0225 or 1.
fn parse_percent(s: &str) -> Option<f64> {
    let n = parse_number(s.strip_suffix('%')?)?;
    Some(decimal::mul(n, 0.01))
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
    /// An amount of money: a `£` cell or anything worked out from one.
    Money(f64),
    /// A percentage, kept as a fraction: a `%` cell, money divided by money,
    /// or anything worked out from a percentage.
    Percent(f64),
    /// A date, as days since 1970-01-01.
    Date(i64),
    Text(String),
    /// The answer to a comparison such as `D3>0`, shown as TRUE or FALSE.
    Bool(bool),
    Error(CellError),
}

/// What a number stands for, which decides how it's shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Plain,
    Money,
    Percent,
    /// Days since 1970-01-01. Formulas work these out on their own, in
    /// `date_arithmetic` and `numbers`, rather than with `and` or `over`.
    Date,
}

impl Kind {
    /// Adding, multiplying or collecting numbers: money wins, so 5% of £200
    /// is money, then percentages.
    fn and(self, other: Kind) -> Kind {
        match (self, other) {
            (Kind::Money, _) | (_, Kind::Money) => Kind::Money,
            (Kind::Percent, _) | (_, Kind::Percent) => Kind::Percent,
            _ => Kind::Plain,
        }
    }

    /// Dividing: money by money is a share of it, shown as a percentage, and
    /// one percentage over another is a plain ratio.
    fn over(self, divisor: Kind) -> Kind {
        match (self, divisor) {
            (Kind::Money, Kind::Money) => Kind::Percent,
            (Kind::Money, _) => Kind::Money,
            (Kind::Percent, Kind::Plain) => Kind::Percent,
            _ => Kind::Plain,
        }
    }
}

/// A number and what it stands for.
#[derive(Debug, Clone, Copy)]
struct Amount {
    n: f64,
    kind: Kind,
    /// An empty cell, read as 0.
    blank: bool,
}

impl Amount {
    fn new(n: f64, kind: Kind) -> Amount {
        Amount {
            n,
            kind,
            blank: false,
        }
    }
}

fn value_error(message: &str) -> CellError {
    error(ErrorKind::Value, message)
}

/// Dates can be moved by a number of days, and one taken from another gives
/// the days between them. A blank taken where a date should be gives a
/// blank, so a payment not made yet isn't 0 days late or a broken cell.
fn date_arithmetic(op: Op, l: Amount, r: Amount) -> Result<Value, CellError> {
    let days = |a: Amount| a.kind == Kind::Plain;
    match (op, l.kind, r.kind) {
        (Op::Sub, Kind::Date, Kind::Date) => finite(l.n - r.n, Kind::Plain),
        (Op::Sub, Kind::Date, _) if days(r) => finite(l.n - r.n, Kind::Date),
        (Op::Sub, _, Kind::Date) if l.blank => Ok(Value::Empty),
        (Op::Sub, _, Kind::Date) => Err(value_error("a date can only be taken from another date")),
        (Op::Add, Kind::Date, Kind::Date) => Err(value_error(
            "two dates can't be added; take one from the other for the days between them",
        )),
        (Op::Add, Kind::Date, _) if days(r) => finite(l.n + r.n, Kind::Date),
        (Op::Add, _, Kind::Date) if days(l) => finite(l.n + r.n, Kind::Date),
        (Op::Add | Op::Sub, _, _) => Err(value_error(
            "a date can only be moved by a number of days, not by money or a percentage",
        )),
        (Op::Mul | Op::Div | Op::Pow, _, _) => Err(value_error(
            "dates can only have days added or taken away, or be taken from each other",
        )),
    }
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
        self.evaluate_on(date::today())
    }

    /// Works out every cell as if `TODAY()` were `today`, in days since
    /// 1970-01-01.
    pub fn evaluate_on(&self, today: i64) -> Vec<Vec<Value>> {
        let mut eval = Evaluator {
            sheet: self,
            state: HashMap::new(),
            today,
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
            Expr::Number(_) | Expr::Money(_) | Expr::Percent(_) | Expr::Text(_) => {}
            Expr::Ref(r) => self.formula_cells_in(*r, *r, out),
            Expr::Range(a, b) => self.formula_cells_in(*a, *b, out),
            Expr::Neg(e) => self.dependencies(e, out),
            Expr::Binary(_, l, r) | Expr::Compare(_, l, r) => {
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
    today: i64,
}

impl Evaluator<'_> {
    fn cell(&mut self, cell: CellRef) -> Value {
        let (source, parsed) = match self.sheet.get(cell) {
            Content::Empty => return Value::Empty,
            Content::Number(n) => return Value::Number(*n),
            Content::Money(n) => return Value::Money(*n),
            Content::Percent(n) => return Value::Percent(*n),
            Content::Date(days) => return Value::Date(*days),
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
            Ok(expr) => self.result(expr),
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

    /// What a formula, or the part of an `IF` it picks, shows. One pointing
    /// at an empty cell shows 0, as in other spreadsheets; date arithmetic
    /// and `IF` can give a blank on purpose.
    fn result(&mut self, expr: &Expr) -> Result<Value, CellError> {
        match self.scalar(expr)? {
            Value::Empty if matches!(expr, Expr::Ref(_)) => Ok(Value::Number(0.0)),
            v => Ok(v),
        }
    }

    /// Evaluates an expression to a single value; errors come back as `Err`.
    fn scalar(&mut self, expr: &Expr) -> Result<Value, CellError> {
        match expr {
            Expr::Number(n) => Ok(Value::Number(*n)),
            Expr::Money(n) => Ok(Value::Money(*n)),
            Expr::Percent(n) => Ok(Value::Percent(*n)),
            Expr::Text(t) => Ok(Value::Text(t.clone())),
            Expr::Ref(r) => match self.cell(*r) {
                Value::Error(e) => Err(e),
                v => Ok(v),
            },
            Expr::Range(a, b) => Err(error(
                ErrorKind::Value,
                format!("the range {a}:{b} needs a function around it, such as SUM({a}:{b})"),
            )),
            Expr::Neg(inner) => {
                let x = self.number(inner)?;
                if x.kind == Kind::Date {
                    return Err(value_error("a date can't be made negative"));
                }
                finite(-x.n, x.kind)
            }
            Expr::Binary(op, l, r) => {
                let (l, r) = (self.number(l)?, self.number(r)?);
                if l.kind == Kind::Date || r.kind == Kind::Date {
                    return date_arithmetic(*op, l, r);
                }
                let kind = match op {
                    Op::Add | Op::Sub | Op::Mul => l.kind.and(r.kind),
                    Op::Div => l.kind.over(r.kind),
                    Op::Pow => l.kind,
                };
                let (l, r) = (l.n, r.n);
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
                finite(n, kind)
            }
            Expr::Compare(cmp, l, r) => {
                let (l, r) = (self.scalar(l)?, self.scalar(r)?);
                compare(*cmp, &l, &r)
            }
            Expr::Call(name, args) => self.call(name, args),
        }
    }

    fn number(&mut self, expr: &Expr) -> Result<Amount, CellError> {
        match self.scalar(expr)? {
            Value::Empty => Ok(Amount {
                blank: true,
                ..Amount::new(0.0, Kind::Plain)
            }),
            Value::Number(n) => Ok(Amount::new(n, Kind::Plain)),
            Value::Money(n) => Ok(Amount::new(n, Kind::Money)),
            Value::Percent(n) => Ok(Amount::new(n, Kind::Percent)),
            Value::Date(days) => Ok(Amount::new(days as f64, Kind::Date)),
            Value::Text(t) => Err(error(
                ErrorKind::Value,
                format!("'{t}' is text, not a number"),
            )),
            Value::Bool(b) => Err(value_error(&format!(
                "{} is a yes-or-no answer, not a number",
                if b { "TRUE" } else { "FALSE" }
            ))),
            Value::Error(e) => Err(e),
        }
    }

    /// The numbers in a function's arguments. Text and empty cells inside
    /// references are skipped, so `SUM(D1:D9)` can include a heading. Also
    /// gives what they stand for together: dates if they're all dates.
    fn numbers(&mut self, args: &[Expr]) -> Result<(Vec<f64>, Kind), CellError> {
        let mut out = Vec::new();
        let mut kind = Kind::Plain;
        let (mut dates, mut others) = (false, false);
        let mut add = |x: Amount| {
            out.push(x.n);
            if x.kind == Kind::Date {
                dates = true;
            } else {
                others = true;
                kind = kind.and(x.kind);
            }
        };
        for arg in args {
            let (a, b) = match arg {
                Expr::Range(a, b) => (*a, *b),
                Expr::Ref(r) => (*r, *r),
                other => {
                    add(self.number(other)?);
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
                        Value::Number(n) => add(Amount::new(n, Kind::Plain)),
                        Value::Money(n) => add(Amount::new(n, Kind::Money)),
                        Value::Percent(n) => add(Amount::new(n, Kind::Percent)),
                        Value::Date(days) => add(Amount::new(days as f64, Kind::Date)),
                        Value::Error(e) => return Err(e),
                        Value::Empty | Value::Text(_) | Value::Bool(_) => {}
                    }
                }
            }
        }
        match (dates, others) {
            (true, true) => Err(value_error("dates and numbers can't be mixed here")),
            (true, false) => Ok((out, Kind::Date)),
            _ => Ok((out, kind)),
        }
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
        match name {
            "IF" => {
                arity(2..=3, "IF(test, if true, if false)")?;
                return self.choose(args);
            }
            "TODAY" => {
                arity(0..=0, "TODAY()")?;
                return Ok(Value::Date(self.today));
            }
            "COUNTIF" => {
                arity(2..=2, "COUNTIF(range, test)")?;
                return self.count_if(args);
            }
            "SUMIF" => {
                arity(
                    2..=3,
                    "SUMIF(range, test) or SUMIF(range, test, range to add)",
                )?;
                return self.sum_if(args);
            }
            _ => {}
        }
        let not_dates = |kind: Kind| {
            if kind == Kind::Date {
                Err(value_error(&format!(
                    "{name} can't be used on dates; MIN and MAX give the earliest and latest"
                )))
            } else {
                Ok(kind)
            }
        };
        let (n, kind) = match name {
            "SUM" => {
                let (nums, kind) = self.numbers(args)?;
                (decimal::sum(&nums), not_dates(kind)?)
            }
            "MIN" | "MAX" => {
                let (nums, kind) = self.numbers(args)?;
                let pick = if name == "MIN" { f64::min } else { f64::max };
                (nums.into_iter().reduce(pick).unwrap_or(0.0), kind)
            }
            "COUNT" => (self.numbers(args)?.0.len() as f64, Kind::Plain),
            "AVERAGE" | "AVG" => {
                let (nums, kind) = self.numbers(args)?;
                if nums.is_empty() {
                    return Err(error(
                        ErrorKind::DivZero,
                        format!("{name} has no numbers to average"),
                    ));
                }
                (decimal::sum(&nums) / nums.len() as f64, not_dates(kind)?)
            }
            "ABS" => {
                arity(1..=1, "ABS(number)")?;
                let x = self.number(&args[0])?;
                (x.n.abs(), not_dates(x.kind)?)
            }
            "ROUND" => {
                arity(1..=2, "ROUND(number) or ROUND(number, places)")?;
                let x = self.number(&args[0])?;
                let places = match args.get(1) {
                    Some(p) => self.number(p)?.n.trunc(),
                    None => 0.0,
                };
                (round(x.n, places), x.kind)
            }
            _ => {
                return Err(error(
                    ErrorKind::Name,
                    format!("there is no function called {name}"),
                ))
            }
        };
        finite(n, kind)
    }
}

impl Evaluator<'_> {
    /// `IF(test, if true, if false)`. Only the part it picks is worked out,
    /// so `IF(B2=0, 0, A2/B2)` doesn't divide by zero. A blank test, such
    /// as comparing a date with a payment not made yet, gives a blank, and
    /// so does a missing `if false`.
    fn choose(&mut self, args: &[Expr]) -> Result<Value, CellError> {
        let test = match self.scalar(&args[0])? {
            Value::Bool(b) => b,
            Value::Number(n) | Value::Money(n) | Value::Percent(n) => n != 0.0,
            Value::Empty => return Ok(Value::Empty),
            Value::Text(t) => {
                return Err(value_error(&format!(
                    "IF needs a test such as D3>0, not the text '{t}'"
                )))
            }
            Value::Date(_) => {
                return Err(value_error(
                    "IF needs a test such as D3>0, not a date; compare it, as in C2>B2",
                ))
            }
            Value::Error(e) => return Err(e),
        };
        match args.get(if test { 1 } else { 2 }) {
            Some(expr) => self.result(expr),
            None => Ok(Value::Empty),
        }
    }
}

/// The corners of a range given to `name`, top left first.
fn range_arg(name: &str, arg: &Expr) -> Result<(CellRef, CellRef), CellError> {
    let (a, b) = match arg {
        Expr::Range(a, b) => (*a, *b),
        Expr::Ref(r) => (*r, *r),
        _ => {
            return Err(value_error(&format!(
                "{name} needs a range of cells such as C2:C13 here"
            )))
        }
    };
    let top = CellRef {
        col: a.col.min(b.col),
        row: a.row.min(b.row),
    };
    let bottom = CellRef {
        col: a.col.max(b.col),
        row: a.row.max(b.row),
    };
    Ok((top, bottom))
}

impl Evaluator<'_> {
    /// `COUNTIF(range, test)`: how many cells in the range pass the test.
    fn count_if(&mut self, args: &[Expr]) -> Result<Value, CellError> {
        let (top, bottom) = range_arg("COUNTIF", &args[0])?;
        let test = Criterion::new(self.scalar(&args[1])?);
        let last_row = bottom.row.min(self.sheet.row_count().saturating_sub(1));
        let last_col = bottom.col.min(self.sheet.col_count().saturating_sub(1));
        let (mut count, mut seen) = (0u64, 0u64);
        for row in top.row..=last_row {
            for col in top.col..=last_col {
                seen += 1;
                match self.cell(CellRef { col, row }) {
                    Value::Error(e) => return Err(e),
                    v if test.matches(&v) => count += 1,
                    _ => {}
                }
            }
        }
        // The rest of the range is past the edge of the sheet, so blank.
        if test.matches(&Value::Empty) {
            let size = (bottom.row - top.row + 1) as u64 * (bottom.col - top.col + 1) as u64;
            count += size - seen;
        }
        Ok(Value::Number(count as f64))
    }

    /// `SUMIF(range, test, range to add)`: the total of the cells to add
    /// whose partner in the first range, in the same place, passes the test.
    /// Without a range to add, the first range is added up.
    fn sum_if(&mut self, args: &[Expr]) -> Result<Value, CellError> {
        let (top, bottom) = range_arg("SUMIF", &args[0])?;
        let test = Criterion::new(self.scalar(&args[1])?);
        let (add_top, add_bottom) = match args.get(2) {
            Some(arg) => range_arg("SUMIF", arg)?,
            None => (top, bottom),
        };
        let (rows, cols) = (bottom.row - top.row + 1, bottom.col - top.col + 1);
        if (
            add_bottom.row - add_top.row + 1,
            add_bottom.col - add_top.col + 1,
        ) != (rows, cols)
        {
            return Err(value_error(&format!(
                "SUMIF's ranges {top}:{bottom} and {add_top}:{add_bottom} need to be the same size"
            )));
        }
        // Pairs past the edge of the sheet are both blank, so add nothing.
        let on_sheet = |start: usize, end: usize, size: usize| end.min(size.saturating_sub(start));
        let (sheet_rows, sheet_cols) = (self.sheet.row_count(), self.sheet.col_count());
        let rows = on_sheet(top.row, rows, sheet_rows).max(on_sheet(add_top.row, rows, sheet_rows));
        let cols = on_sheet(top.col, cols, sheet_cols).max(on_sheet(add_top.col, cols, sheet_cols));
        let mut nums = Vec::new();
        let mut kind = Kind::Plain;
        for dr in 0..rows {
            for dc in 0..cols {
                let tested = self.cell(CellRef {
                    col: top.col + dc,
                    row: top.row + dr,
                });
                if let Value::Error(e) = tested {
                    return Err(e);
                }
                if !test.matches(&tested) {
                    continue;
                }
                let (n, k) =
                    match self.cell(CellRef {
                        col: add_top.col + dc,
                        row: add_top.row + dr,
                    }) {
                        Value::Number(n) => (n, Kind::Plain),
                        Value::Money(n) => (n, Kind::Money),
                        Value::Percent(n) => (n, Kind::Percent),
                        Value::Date(_) => return Err(value_error(
                            "SUMIF can't add up dates; MIN and MAX give the earliest and latest",
                        )),
                        Value::Error(e) => return Err(e),
                        Value::Empty | Value::Text(_) | Value::Bool(_) => continue,
                    };
                nums.push(n);
                kind = kind.and(k);
            }
        }
        finite(decimal::sum(&nums), kind)
    }
}

/// Compares two values. Numbers, money and percentages compare by size,
/// dates by which is later, and words alphabetically, ignoring capitals. A
/// blank is 0 next to a number and empty words next to words; next to a
/// date it gives a blank, as taking a date from it does. Things of
/// different sorts are never equal and can't be put in order.
pub fn compare(cmp: Cmp, l: &Value, r: &Value) -> Result<Value, CellError> {
    use std::cmp::Ordering;
    for v in [l, r] {
        if let Value::Error(e) = v {
            return Err(e.clone());
        }
    }
    enum Sort {
        Blank,
        Number(f64),
        Date(i64),
        Words(String),
        Answer(bool),
    }
    let sort = |v: &Value| match v {
        Value::Empty => Sort::Blank,
        Value::Number(n) | Value::Money(n) | Value::Percent(n) => Sort::Number(*n),
        Value::Date(d) => Sort::Date(*d),
        Value::Text(t) => Sort::Words(t.to_lowercase()),
        Value::Bool(b) => Sort::Answer(*b),
        Value::Error(_) => Sort::Blank,
    };
    let describe = |s: &Sort| match s {
        Sort::Blank => "a blank",
        Sort::Number(_) => "a number",
        Sort::Date(_) => "a date",
        Sort::Words(_) => "text",
        Sort::Answer(_) => "a yes-or-no answer",
    };
    let (l, r) = match (sort(l), sort(r)) {
        (Sort::Blank, Sort::Date(_)) | (Sort::Date(_), Sort::Blank) => return Ok(Value::Empty),
        (Sort::Blank, r @ Sort::Number(_)) => (Sort::Number(0.0), r),
        (l @ Sort::Number(_), Sort::Blank) => (l, Sort::Number(0.0)),
        (Sort::Blank, r @ Sort::Words(_)) => (Sort::Words(String::new()), r),
        (l @ Sort::Words(_), Sort::Blank) => (l, Sort::Words(String::new())),
        (Sort::Blank, r @ Sort::Answer(_)) => (Sort::Answer(false), r),
        (l @ Sort::Answer(_), Sort::Blank) => (l, Sort::Answer(false)),
        pair => pair,
    };
    let order = match (&l, &r) {
        (Sort::Blank, Sort::Blank) => Some(Ordering::Equal),
        (Sort::Number(a), Sort::Number(b)) => a.partial_cmp(b),
        (Sort::Date(a), Sort::Date(b)) => Some(a.cmp(b)),
        (Sort::Words(a), Sort::Words(b)) => Some(a.cmp(b)),
        (Sort::Answer(a), Sort::Answer(b)) => Some(a.cmp(b)),
        _ => None,
    };
    match (order, cmp) {
        (Some(order), _) => Ok(Value::Bool(cmp.holds(order))),
        (None, Cmp::Eq) => Ok(Value::Bool(false)),
        (None, Cmp::Ne) => Ok(Value::Bool(true)),
        (None, _) => Err(value_error(&format!(
            "{} and {} can't be put in order",
            describe(&l),
            describe(&r)
        ))),
    }
}

fn finite(n: f64, kind: Kind) -> Result<Value, CellError> {
    if !n.is_finite() {
        return Err(error(
            ErrorKind::Num,
            "the result is too large or not a real number",
        ));
    }
    Ok(match kind {
        Kind::Plain => Value::Number(n),
        Kind::Money => Value::Money(n),
        Kind::Percent => Value::Percent(n),
        Kind::Date if n.fract() != 0.0 => {
            return Err(value_error("a date can only be moved by whole days"))
        }
        Kind::Date if !(date::FIRST as f64..=date::LAST as f64).contains(&n) => {
            return Err(error(
                ErrorKind::Num,
                "the date is before 0001-01-01 or after 9999-12-31",
            ))
        }
        Kind::Date => Value::Date(n as i64),
    })
}

/// Rounds half away from zero. The scaled value is first snapped to nine
/// decimal places so that, say, 2.675 (stored as 2.67499999…) rounds to 2.68.
pub fn round(x: f64, places: f64) -> f64 {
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
                Value::Date(date::parse("2026-01-10").unwrap()),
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
    fn reads_amounts_of_money() {
        let v =
            eval("£42.00,£21,-£5.50,£-5.50,\"£1,234.56\",£.5,£0,£1,23,£,£-,-£-1,£42p,£1e3,£ 4,\"£12,34\"\n");
        let money = Value::Money;
        let text = |t: &str| Value::Text(t.into());
        assert_eq!(
            v[0],
            vec![
                money(42.0),
                money(21.0),
                money(-5.5),
                money(-5.5),
                money(1234.56),
                money(0.5),
                money(0.0),
                // Unquoted, £1,23 is two cells.
                money(1.0),
                num(23.0),
                text("£"),
                text("£-"),
                text("-£-1"),
                text("£42p"),
                text("£1e3"),
                text("£ 4"),
                text("£12,34"),
            ]
        );
    }

    #[test]
    fn whatever_is_worked_out_from_money_is_money() {
        let money = Value::Money;
        let v = eval(
            "Rent,Paid,Due\n£42.00,£21.00,=A2-B2\n£11.50,,=A3-B3\n\
             =SUM(A2:A3),=SUM(B2:B3),=SUM(C2:C3)\n\
             =A2*2,=A2/4,=A2/B2,=A2^2,=-A2,=2-A2\n\
             =AVERAGE(A2:A3),=MIN(A2:A3),=MAX(A2:B3),=COUNT(A2:B3),=ROUND(A2/3,2),=ABS(-A2)\n\
             =A2+£0.50,=£5,=1+2,=SUM(1,2),=B3,=SUM(A2:A3)-A4\n",
        );
        assert_eq!(v[3][..3], [money(53.5), money(21.0), money(32.5)]);
        assert_eq!(
            v[4],
            vec![
                money(84.0),
                money(10.5),
                Value::Percent(2.0),
                money(1764.0),
                money(-42.0),
                money(-40.0)
            ]
        );
        assert_eq!(
            v[5],
            vec![
                money(26.75),
                money(11.5),
                money(42.0),
                num(3.0),
                money(14.0),
                money(42.0)
            ]
        );
        assert_eq!(
            v[6],
            vec![
                money(42.5),
                money(5.0),
                num(3.0),
                num(3.0),
                num(0.0),
                money(0.0)
            ]
        );
    }

    #[test]
    fn reads_percentages() {
        let v = eval("5%,2.25%,-12.5%,100%,\"7%\",0.5%,%,5 %,5%%,£5%,1e3x%\n");
        let percent = Value::Percent;
        let text = |t: &str| Value::Text(t.into());
        assert_eq!(
            v[0],
            vec![
                percent(0.05),
                percent(0.0225),
                percent(-0.125),
                percent(1.0),
                percent(0.07),
                percent(0.005),
                text("%"),
                text("5 %"),
                text("5%%"),
                text("£5%"),
                text("1e3x%"),
            ]
        );
    }

    #[test]
    fn percentages_of_money_and_shares_of_money() {
        let (money, percent) = (Value::Money, Value::Percent);
        let v = eval(
            "Line,Quarter,Share\nRent,£168.00,=B2/B$4\nSeeds,£30.50,=B3/B4\nTotal,=SUM(B2:B3),=SUM(C2:C3)\n\
             5%,=B4*A5,=A5*B4,=B4+B4*A5,=B4/A5,=A5*2\n\
             =A5+1%,=A5/A5,=A5/2,=2/A5,=AVERAGE(A5:A6),=A5*0+7%\n",
        );
        assert_eq!(v[3][1], money(198.5));
        assert_eq!(v[3][2], percent(1.0));
        assert_eq!(
            v[4],
            vec![
                percent(0.05),
                money(9.925),
                money(9.925),
                money(208.425),
                money(3970.0),
                percent(0.1)
            ]
        );
        assert_eq!(
            v[5],
            vec![
                percent(0.06),
                num(1.0),
                percent(0.025),
                num(40.0),
                percent(0.055),
                percent(0.07)
            ]
        );
    }

    #[test]
    fn dates_give_days_between_and_move_by_days() {
        let day = |s: &str| Value::Date(date::parse(s).unwrap());
        let v = eval(
            "Tenant,Due,Paid,Days late,Reminder\n\
             A,2026-10-01,2026-10-08,=C2-B2,=B2+28\n\
             B,2026-10-01,\"2026-09-29\",=C3-B3,=28+C3\n\
             C,2026-10-01,,=C4-B4,=B4-7\n\
             ,=MIN(B2:B4),=MAX(C2:C4),=AVERAGE(D2:D4),=COUNT(C2:C4)\n\
             2028-02-28,=A6+1,=D4+1,=MAX(D2:D4),=ROUND(B2)\n",
        );
        assert_eq!(v[1][3..], [num(7.0), day("2026-10-29")]);
        assert_eq!(v[2][3..], [num(-2.0), day("2026-10-27")]);
        // C hasn't paid yet.
        assert_eq!(v[3][3..], [Value::Empty, day("2026-09-24")]);
        assert_eq!(
            v[4][1..],
            [day("2026-10-01"), day("2026-10-08"), num(2.5), num(2.0)]
        );
        assert_eq!(
            v[5][1..],
            [day("2028-02-29"), num(1.0), num(7.0), day("2026-10-01")]
        );
    }

    #[test]
    fn dates_only_do_what_makes_sense() {
        let v = eval(
            "2026-10-01,2026-10-08,7\n\
             =A1+B1,=A1*2,=A1/2,=-A1,=5-A1,=A1+£5,=A1+5%,=A1+0.5,=A1+1e9\n\
             =SUM(A1:B1),=AVERAGE(A1:B1),=ABS(A1),=MAX(A1:C1),=MIN(A1,7)\n",
        );
        let messages: Vec<(ErrorKind, &str)> = v[1..]
            .iter()
            .flatten()
            .filter_map(|cell| match cell {
                Value::Error(e) => Some((e.kind, e.message.as_str())),
                _ => None,
            })
            .collect();
        use ErrorKind::{Num, Value as V};
        assert_eq!(
            messages,
            [
                (
                    V,
                    "two dates can't be added; take one from the other for the days between them"
                ),
                (
                    V,
                    "dates can only have days added or taken away, or be taken from each other"
                ),
                (
                    V,
                    "dates can only have days added or taken away, or be taken from each other"
                ),
                (V, "a date can't be made negative"),
                (V, "a date can only be taken from another date"),
                (
                    V,
                    "a date can only be moved by a number of days, not by money or a percentage"
                ),
                (
                    V,
                    "a date can only be moved by a number of days, not by money or a percentage"
                ),
                (V, "a date can only be moved by whole days"),
                (Num, "the date is before 0001-01-01 or after 9999-12-31"),
                (
                    V,
                    "SUM can't be used on dates; MIN and MAX give the earliest and latest"
                ),
                (
                    V,
                    "AVERAGE can't be used on dates; MIN and MAX give the earliest and latest"
                ),
                (
                    V,
                    "ABS can't be used on dates; MIN and MAX give the earliest and latest"
                ),
                (V, "dates and numbers can't be mixed here"),
                (V, "dates and numbers can't be mixed here"),
            ]
        );
    }

    #[test]
    fn status_says_owes_or_paid() {
        let v = eval(
            "Tenant,Due,Paid,Owing,Status\n\
             A,£42.00,£21.00,=B2-C2,=IF(D2>0,\"owes\",\"paid\")\n\
             B,£21.00,£21.00,=B3-C3,=IF(D3>0,\"owes\",\"paid\")\n\
             C,£21.00,£25.00,=B4-C4,=IF(D4>0,\"owes\",\"paid\")\n\
             D,,,=B5-C5,=IF(D5>0,\"owes\",\"paid\")\n\
             E,£0.10,£0.07,=B6-C6-0.03,=IF(D6>0,\"owes\",\"paid\")\n",
        );
        let status: Vec<&Value> = v[1..].iter().map(|row| &row[4]).collect();
        let text = |t: &str| Value::Text(t.into());
        assert_eq!(
            status,
            [
                &text("owes"),
                &text("paid"),
                &text("paid"),
                &text("paid"),
                &text("paid")
            ]
        );
    }

    #[test]
    fn comparisons() {
        let v = eval(
            ",2026-10-01,2026-10-08\n\
             =1<2,=£5>=5,=10%=0.1,=0.1+0.2=0.3,=\"Paid\"=\"paid\",=\"a\"<\"b\",=A1=\"\",=A1=0,=A1<>1\n\
             =C1>B1,=C1-B1=7,=A1>B1,=\"1\"=1,=B1<>5,=(1<2)=(2>1)\n\
             =\"a\"<1,=C1>0,=(1<2)+1,=SUM(B2:C2)\n",
        );
        let (t, f) = (Value::Bool(true), Value::Bool(false));
        assert_eq!(v[1], vec![t.clone(); 9]);
        assert_eq!(
            v[2][..6],
            [t.clone(), t.clone(), Value::Empty, f, t.clone(), t]
        );
        let messages: Vec<String> = v[3][..3]
            .iter()
            .map(|cell| match cell {
                Value::Error(e) => e.message.clone(),
                other => panic!("expected an error, got {other:?}"),
            })
            .collect();
        assert_eq!(
            messages,
            [
                "text and a number can't be put in order",
                "a date and a number can't be put in order",
                "TRUE is a yes-or-no answer, not a number",
            ]
        );
        assert_eq!(v[3][3], num(0.0), "SUM skips yes-or-no answers");
    }

    #[test]
    fn if_picks_one_part_and_works_out_only_that() {
        let v = eval(
            ",2026-10-01,2026-10-08\n\
             =IF(0,1,2),=IF(£5,\"y\",\"n\"),=IF(1>2,\"y\"),=IF(A1=0,0,1/A1),=IF(1,A1,2),=IF(D1>B1,\"late\",\"on time\"),=if(C1>B1,C1-B1,0)\n\
             =IF(\"x\",1,2),=IF(B1,1,2),=IF(1),=IF(1/0>0,1,2),=IF(1,2,3,4)\n",
        );
        assert_eq!(
            v[1][..7],
            [
                num(2.0),
                Value::Text("y".into()),
                Value::Empty,
                num(0.0),
                num(0.0),
                Value::Empty,
                num(7.0)
            ]
        );
        let errors: Vec<(ErrorKind, &str)> = v[2][..5]
            .iter()
            .map(|cell| match cell {
                Value::Error(e) => (e.kind, e.message.as_str()),
                other => panic!("expected an error, got {other:?}"),
            })
            .collect();
        use ErrorKind::{DivZero, Value as V};
        assert_eq!(
            errors,
            [
                (V, "IF needs a test such as D3>0, not the text 'x'"),
                (
                    V,
                    "IF needs a test such as D3>0, not a date; compare it, as in C2>B2"
                ),
                (V, "IF is written IF(test, if true, if false)"),
                (DivZero, "division by zero"),
                (V, "IF is written IF(test, if true, if false)"),
            ]
        );
    }

    #[test]
    fn rent_by_plot_size_and_tenants_who_owe() {
        let mut csv = String::from("Plot,Tenant,Size,Rent,Paid,Owing\n");
        for (plot, size, rent, paid) in [
            ("1", "full", "£42.00", "£42.00"),
            ("2A", "half", "£21.00", "£10.50"),
            ("2B", "Half", "£21.00", "£21.00"),
            ("3", "full", "£42.00", ""),
            ("4", "half", "£21.00", "£25.00"),
        ] {
            csv.push_str(&format!("{plot},T,{size},{rent},{paid},=D{{r}}-E{{r}}\n"));
        }
        let csv: String = csv
            .lines()
            .enumerate()
            .map(|(i, line)| line.replace("{r}", &(i + 1).to_string()) + "\n")
            .collect();
        let csv = csv
            + "\n\n\n\n\n\n\n\
             =SUMIF(C2:C13,\"full\",D2:D13),=SUMIF(C2:C13,\"half\",D2:D13),=COUNTIF(F2:F13,\">0\"),\
             =SUMIF(F2:F13,\">0\"),=COUNTIF(C2:C13,\"half\"),=COUNTIF(E2:E13,\"\"),=SUMIF(C2:C13,A15,D2:D13)\n\
             full\n";
        let v = eval(&csv);
        let money = Value::Money;
        assert_eq!(
            v[13][..7],
            [
                money(84.0),
                money(63.0),
                num(2.0),
                money(52.5),
                num(3.0),
                num(8.0),
                money(84.0)
            ]
        );
    }

    #[test]
    fn sumif_and_countif_problems() {
        let v = eval(
            "a,1\n=1/0,2\n\
             =SUMIF(A1:A2,\"a\",B1:B3),=SUMIF(1,\"a\"),=COUNTIF(A1:A2,\"a\"),=COUNTIF(A1:A9),=SUMIF(B1:B2,\">0\",A1:A2),=COUNTIF(F1:F3,\">0\")\n\
             2026-10-01,=SUMIF(A4:A4,\">0\",A4:A4),=SUMIF(B1:B2,\">1\",A4:A5),=COUNTIF(A1:A99999,\"<>\")\n",
        );
        let messages: Vec<&str> = v[2]
            .iter()
            .map(|cell| match cell {
                Value::Error(e) => e.message.as_str(),
                other => panic!("expected an error, got {other:?}"),
            })
            .collect();
        assert_eq!(
            messages,
            [
                "SUMIF's ranges A1:A2 and B1:B3 need to be the same size",
                "SUMIF needs a range of cells such as C2:C13 here",
                "division by zero",
                "COUNTIF is written COUNTIF(range, test)",
                "division by zero",
                "F3 (=COUNTIF(F1:F3,\">0\")) ends up depending on its own value",
            ]
        );
        assert_eq!(v[3][1], num(0.0), "a date isn't above the number 0");
        assert_eq!(v[3][2], num(0.0), "A5 is blank");
        assert_eq!(kind(&v[3][3]), ErrorKind::DivZero);
        let v = eval(
            "2026-10-01,1,=SUMIF(B1,1,A1),=COUNTIF(A1:A99999,\"<>\"),=COUNTIF(B1:B99999,\"\")\n",
        );
        assert_eq!(
            v[0][2..],
            [
                Value::Error(CellError {
                    kind: ErrorKind::Value,
                    message: "SUMIF can't add up dates; MIN and MAX give the earliest and latest"
                        .into(),
                    origin: CellRef::parse("C1"),
                }),
                num(1.0),
                num(99998.0)
            ]
        );
    }

    #[test]
    fn days_overdue_up_to_today() {
        let day = |s: &str| date::parse(s).unwrap();
        let v = Sheet::from_csv(
            "Tenant,Due,Paid,Days late\n\
             A,2026-10-01,2026-10-08,\"=IF(C2=\"\"\"\",TODAY()-B2,C2-B2)\"\n\
             B,2026-10-01,,=IF(C3=\"\",TODAY()-B3,C3-B3)\n\
             C,2026-11-01,,=IF(C4=\"\",TODAY()-B4,C4-B4)\n\
             ,=TODAY(),=TODAY()+28,=today(),=TODAY(1)\n",
        )
        .evaluate_on(day("2026-10-15"));
        let days_late: Vec<&Value> = v[1..4].iter().map(|row| &row[3]).collect();
        assert_eq!(days_late, [&num(7.0), &num(14.0), &num(-17.0)]);
        assert_eq!(
            v[4][1..4],
            [
                Value::Date(day("2026-10-15")),
                Value::Date(day("2026-11-12")),
                Value::Date(day("2026-10-15"))
            ]
        );
        match &v[4][4] {
            Value::Error(e) => assert_eq!(e.message, "TODAY is written TODAY()"),
            other => panic!("expected an error, got {other:?}"),
        }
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
