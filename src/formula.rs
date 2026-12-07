//! Cell references and the formula language: numbers, words in quotes, cell
//! references, ranges, `+ - * / ^`, comparisons such as `D3>0`, brackets and
//! function calls such as `SUM(D2:D9)`.

use std::fmt;

use crate::decimal;

/// A cell position, counted from zero. `A1` is column 0, row 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CellRef {
    pub col: usize,
    pub row: usize,
}

impl CellRef {
    /// Parses a reference like `D2`, `ab10` or `$D$2` (the `$` signs are
    /// accepted for compatibility and make no difference).
    pub fn parse(s: &str) -> Option<CellRef> {
        let s = s.strip_prefix('$').unwrap_or(s);
        let letters = s.chars().take_while(|c| c.is_ascii_alphabetic()).count();
        if letters == 0 || letters > 3 {
            return None;
        }
        let (col_part, rest) = s.split_at(letters);
        let row_part = rest.strip_prefix('$').unwrap_or(rest);
        if row_part.is_empty() || !row_part.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let row: usize = row_part.parse().ok()?;
        if row == 0 {
            return None;
        }
        let col = col_part.chars().fold(0, |n, c| {
            n * 26 + (c.to_ascii_uppercase() as usize - 'A' as usize + 1)
        });
        Some(CellRef {
            col: col - 1,
            row: row - 1,
        })
    }
}

impl fmt::Display for CellRef {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}{}", column_name(self.col), self.row + 1)
    }
}

/// The letters for a column: 0 is `A`, 25 is `Z`, 26 is `AA`.
pub fn column_name(col: usize) -> String {
    let mut n = col + 1;
    let mut letters = Vec::new();
    while n > 0 {
        let rem = (n - 1) % 26;
        letters.push(b'A' + rem as u8);
        n = (n - 1) / 26;
    }
    letters.reverse();
    String::from_utf8(letters).unwrap()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
}

/// A comparison: `=`, `<>`, `<`, `<=`, `>` or `>=`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cmp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Cmp {
    pub fn holds(self, order: std::cmp::Ordering) -> bool {
        use std::cmp::Ordering::*;
        match self {
            Cmp::Eq => order == Equal,
            Cmp::Ne => order != Equal,
            Cmp::Lt => order == Less,
            Cmp::Le => order != Greater,
            Cmp::Gt => order == Greater,
            Cmp::Ge => order != Less,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Number(f64),
    /// An amount written with `£`, such as `£5.50`.
    Money(f64),
    /// A percentage written with `%`, as the fraction it stands for: `5%` is 0.05.
    Percent(f64),
    /// Words in double quotes, such as `"owes"`.
    Text(String),
    Ref(CellRef),
    Range(CellRef, CellRef),
    Neg(Box<Expr>),
    Binary(Op, Box<Expr>, Box<Expr>),
    Compare(Cmp, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(f64),
    Money(f64),
    Percent(f64),
    Text(String),
    Word(String),
    LParen,
    RParen,
    Comma,
    Colon,
    Op(char),
    Cmp(Cmp),
}

fn tokenize(src: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = src.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() || c == '.' || c == '£' {
            let money = c == '£';
            if money {
                i += 1;
            }
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            if i < chars.len() && matches!(chars[i], 'e' | 'E') {
                let mut j = i + 1;
                if j < chars.len() && matches!(chars[j], '+' | '-') {
                    j += 1;
                }
                if j < chars.len() && chars[j].is_ascii_digit() {
                    i = j;
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            let text: String = chars[start..i].iter().collect();
            if money && text.is_empty() {
                return Err("'£' needs an amount after it, such as £5.50".into());
            }
            let n = text
                .parse()
                .map_err(|_| format!("'{text}' is not a number"))?;
            let percent = chars.get(i) == Some(&'%');
            tokens.push(match (money, percent) {
                (false, false) => Token::Number(n),
                (true, false) => Token::Money(n),
                (false, true) => {
                    i += 1;
                    Token::Percent(decimal::mul(n, 0.01))
                }
                (true, true) => return Err(format!("'£{text}%' can't be money and a percentage")),
            });
        } else if c.is_ascii_alphabetic() || c == '$' || c == '_' {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric() || matches!(chars[i], '$' | '_'))
            {
                i += 1;
            }
            tokens.push(Token::Word(chars[start..i].iter().collect()));
        } else if c == '"' {
            // Two quotes in a row stand for one quote in the words.
            let mut text = String::new();
            i += 1;
            loop {
                match chars.get(i) {
                    None => return Err("the quote before the words isn't closed".into()),
                    Some('"') if chars.get(i + 1) == Some(&'"') => {
                        text.push('"');
                        i += 2;
                    }
                    Some('"') => break,
                    Some(&c) => {
                        text.push(c);
                        i += 1;
                    }
                }
            }
            i += 1;
            tokens.push(Token::Text(text));
        } else if matches!(c, '<' | '>' | '=') {
            let (cmp, len) = match (c, chars.get(i + 1)) {
                ('<', Some('=')) => (Cmp::Le, 2),
                ('<', Some('>')) => (Cmp::Ne, 2),
                ('>', Some('=')) => (Cmp::Ge, 2),
                ('<', _) => (Cmp::Lt, 1),
                ('>', _) => (Cmp::Gt, 1),
                _ => (Cmp::Eq, 1),
            };
            tokens.push(Token::Cmp(cmp));
            i += len;
        } else {
            tokens.push(match c {
                '(' => Token::LParen,
                ')' => Token::RParen,
                // LibreOffice writes `;` between function arguments.
                ',' | ';' => Token::Comma,
                ':' => Token::Colon,
                '+' | '-' | '*' | '/' | '^' => Token::Op(c),
                _ => return Err(format!("unexpected '{c}'")),
            });
            i += 1;
        }
    }
    Ok(tokens)
}

/// Parses formula text without its leading `=`.
pub fn parse(src: &str) -> Result<Expr, String> {
    let mut parser = Parser {
        tokens: tokenize(src)?,
        pos: 0,
    };
    if parser.tokens.is_empty() {
        return Err("empty formula".into());
    }
    let expr = parser.comparison()?;
    match parser.peek() {
        None => Ok(expr),
        Some(Token::RParen) => Err("unmatched ')'".into()),
        Some(t) => Err(format!("unexpected {}", describe(t))),
    }
}

fn describe(t: &Token) -> String {
    match t {
        Token::Number(n) => format!("number {n}"),
        Token::Money(n) => format!("amount £{n}"),
        Token::Percent(n) => format!("percentage {}%", decimal::mul(*n, 100.0)),
        Token::Text(t) => format!("\"{t}\""),
        Token::Word(w) => format!("'{w}'"),
        Token::LParen => "'('".into(),
        Token::RParen => "')'".into(),
        Token::Comma => "','".into(),
        Token::Colon => "':'".into(),
        Token::Op(c) => format!("'{c}'"),
        Token::Cmp(cmp) => {
            let op = match cmp {
                Cmp::Eq => "=",
                Cmp::Ne => "<>",
                Cmp::Lt => "<",
                Cmp::Le => "<=",
                Cmp::Gt => ">",
                Cmp::Ge => ">=",
            };
            format!("'{op}'")
        }
    }
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Token> {
        let t = self.tokens.get(self.pos).cloned();
        self.pos += 1;
        t
    }

    fn eat_op(&mut self, ops: &[char]) -> Option<char> {
        match self.peek() {
            Some(Token::Op(c)) if ops.contains(c) => {
                let c = *c;
                self.pos += 1;
                Some(c)
            }
            _ => None,
        }
    }

    /// Comparisons come last, so `D3-E3>0` compares the difference. There's
    /// at most one, because `1<2<3` would compare a yes-or-no answer with 3.
    fn comparison(&mut self) -> Result<Expr, String> {
        let left = self.sum()?;
        let Some(&Token::Cmp(cmp)) = self.peek() else {
            return Ok(left);
        };
        self.pos += 1;
        let right = self.sum()?;
        if let Some(Token::Cmp(_)) = self.peek() {
            return Err("only one comparison is allowed at a time".into());
        }
        Ok(Expr::Compare(cmp, Box::new(left), Box::new(right)))
    }

    fn sum(&mut self) -> Result<Expr, String> {
        let mut left = self.product()?;
        while let Some(c) = self.eat_op(&['+', '-']) {
            let op = if c == '+' { Op::Add } else { Op::Sub };
            left = Expr::Binary(op, Box::new(left), Box::new(self.product()?));
        }
        Ok(left)
    }

    fn product(&mut self) -> Result<Expr, String> {
        let mut left = self.power()?;
        while let Some(c) = self.eat_op(&['*', '/']) {
            let op = if c == '*' { Op::Mul } else { Op::Div };
            left = Expr::Binary(op, Box::new(left), Box::new(self.power()?));
        }
        Ok(left)
    }

    // Like other spreadsheets, a leading minus binds tighter than `^`, so
    // `-2^2` is 4.
    fn power(&mut self) -> Result<Expr, String> {
        let base = self.unary()?;
        if self.eat_op(&['^']).is_some() {
            return Ok(Expr::Binary(
                Op::Pow,
                Box::new(base),
                Box::new(self.power()?),
            ));
        }
        Ok(base)
    }

    fn unary(&mut self) -> Result<Expr, String> {
        match self.eat_op(&['-', '+']) {
            Some('-') => Ok(Expr::Neg(Box::new(self.unary()?))),
            Some(_) => self.unary(),
            None => self.primary(),
        }
    }

    fn primary(&mut self) -> Result<Expr, String> {
        match self.next() {
            Some(Token::Number(n)) => Ok(Expr::Number(n)),
            Some(Token::Money(n)) => Ok(Expr::Money(n)),
            Some(Token::Percent(n)) => Ok(Expr::Percent(n)),
            Some(Token::Text(t)) => Ok(Expr::Text(t)),
            Some(Token::LParen) => {
                let inner = self.comparison()?;
                match self.next() {
                    Some(Token::RParen) => Ok(inner),
                    _ => Err("missing ')'".into()),
                }
            }
            Some(Token::Word(word)) => {
                if self.peek() == Some(&Token::LParen) {
                    self.pos += 1;
                    return Ok(Expr::Call(word.to_ascii_uppercase(), self.arguments()?));
                }
                let start = CellRef::parse(&word)
                    .ok_or_else(|| format!("'{word}' is not a cell reference"))?;
                if self.peek() != Some(&Token::Colon) {
                    return Ok(Expr::Ref(start));
                }
                self.pos += 1;
                match self.next() {
                    Some(Token::Word(w)) => match CellRef::parse(&w) {
                        Some(end) => Ok(Expr::Range(start, end)),
                        None => Err(format!("'{w}' is not a cell reference")),
                    },
                    _ => Err(format!("range {word}: needs a cell after ':'")),
                }
            }
            Some(t) => Err(format!("unexpected {}", describe(&t))),
            None => Err("formula ends too soon".into()),
        }
    }

    fn arguments(&mut self) -> Result<Vec<Expr>, String> {
        let mut args = Vec::new();
        if self.peek() == Some(&Token::RParen) {
            self.pos += 1;
            return Ok(args);
        }
        loop {
            args.push(self.comparison()?);
            match self.next() {
                Some(Token::Comma) => {}
                Some(Token::RParen) => return Ok(args),
                _ => return Err("missing ')' after function arguments".into()),
            }
        }
    }
}

/// Rows or columns: which way cells are counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    Row,
    Col,
}

impl Axis {
    /// How a row or column is written: `5` for row 4 counting from zero,
    /// `E` for column 4.
    pub fn name(self, n: usize) -> String {
        match self {
            Axis::Row => (n + 1).to_string(),
            Axis::Col => column_name(n),
        }
    }

    /// `row` or `column`.
    pub fn word(self) -> &'static str {
        match self {
            Axis::Row => "row",
            Axis::Col => "column",
        }
    }
}

impl CellRef {
    /// The cell's row or column, counted from zero.
    pub fn along(self, axis: Axis) -> usize {
        match axis {
            Axis::Row => self.row,
            Axis::Col => self.col,
        }
    }

    /// The cell with its row or column changed to `n`.
    pub fn with(self, axis: Axis, n: usize) -> CellRef {
        match axis {
            Axis::Row => CellRef { row: n, ..self },
            Axis::Col => CellRef { col: n, ..self },
        }
    }
}

/// A cell reference written in a formula.
#[derive(Debug, Clone, PartialEq)]
pub struct Written {
    pub cell: CellRef,
    /// Where its column letters are in the formula, counted in characters.
    pub col_letters: std::ops::Range<usize>,
    /// Whether the column letters have a `$` before them, as in `$B5`, so
    /// copying the formula to another column keeps them.
    pub col_fixed: bool,
    /// Where its row number is in the formula, counted in characters.
    pub row_digits: std::ops::Range<usize>,
    /// Whether the row number has a `$` before it, as in `B$5`, so copying
    /// the formula to another row keeps it.
    pub row_fixed: bool,
}

impl Written {
    /// Where its row number or column letters are in the formula.
    pub fn span(&self, axis: Axis) -> std::ops::Range<usize> {
        match axis {
            Axis::Row => self.row_digits.clone(),
            Axis::Col => self.col_letters.clone(),
        }
    }

    /// Whether its row or column has a `$` before it.
    pub fn fixed(&self, axis: Axis) -> bool {
        match axis {
            Axis::Row => self.row_fixed,
            Axis::Col => self.col_fixed,
        }
    }
}

/// A cell or a range, such as `D2` or `D2:D7`, as written in a formula.
#[derive(Debug, Clone, PartialEq)]
pub enum Reference {
    Cell(Written),
    Range(Written, Written),
}

/// Finds the cell references and ranges in formula text, reading it the way
/// [`parse`] does but carrying on past mistakes, so a formula with a
/// missing bracket or quote still gives the references it has. Words in
/// quotes and names of functions aren't references.
pub fn references(src: &str) -> Vec<Reference> {
    enum Lex {
        Cell(Written),
        Colon,
        LParen,
        Other,
    }
    let chars: Vec<char> = src.chars().collect();
    let mut lexed = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let start = i;
        i += 1;
        if c.is_whitespace() {
            continue;
        }
        if c.is_ascii_digit() || c == '.' || c == '£' {
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            if i < chars.len() && matches!(chars[i], 'e' | 'E') {
                let mut j = i + 1;
                if j < chars.len() && matches!(chars[j], '+' | '-') {
                    j += 1;
                }
                if j < chars.len() && chars[j].is_ascii_digit() {
                    i = j;
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            lexed.push(Lex::Other);
        } else if c.is_ascii_alphabetic() || c == '$' || c == '_' {
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric() || matches!(chars[i], '$' | '_'))
            {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            let digits = chars[start..i]
                .iter()
                .rev()
                .take_while(|c| c.is_ascii_digit())
                .count();
            lexed.push(match CellRef::parse(&word) {
                Some(cell) => {
                    let col_fixed = c == '$';
                    let letters = start + usize::from(col_fixed);
                    let letters_end = letters
                        + chars[letters..i]
                            .iter()
                            .take_while(|c| c.is_ascii_alphabetic())
                            .count();
                    Lex::Cell(Written {
                        cell,
                        col_letters: letters..letters_end,
                        col_fixed,
                        row_digits: i - digits..i,
                        row_fixed: chars[i - digits - 1] == '$',
                    })
                }
                None => Lex::Other,
            });
        } else if c == '"' {
            while i < chars.len() {
                i += 1;
                if chars[i - 1] == '"' {
                    if chars.get(i) != Some(&'"') {
                        break;
                    }
                    i += 1;
                }
            }
            lexed.push(Lex::Other);
        } else {
            lexed.push(match c {
                ':' => Lex::Colon,
                '(' => Lex::LParen,
                _ => Lex::Other,
            });
        }
    }

    let mut out = Vec::new();
    let mut lexed = lexed.into_iter().peekable();
    while let Some(lex) = lexed.next() {
        let Lex::Cell(first) = lex else { continue };
        match lexed.peek() {
            // A function whose name looks like a cell, such as LOG10.
            Some(Lex::LParen) => continue,
            Some(Lex::Colon) => {
                lexed.next();
                match lexed.next() {
                    Some(Lex::Cell(last)) => out.push(Reference::Range(first, last)),
                    _ => out.push(Reference::Cell(first)),
                }
            }
            _ => out.push(Reference::Cell(first)),
        }
    }
    out
}

/// The formula, starting with `=`, as it would be one row lower or one
/// column to the right: `=D5+E5` moved down is `=D6+E6`. Rows or columns
/// fixed with `$`, as in `B$12`, stay as they are.
pub fn moved_on(formula: &str, axis: Axis) -> String {
    let mut chars: Vec<char> = formula.chars().collect();
    let src = formula.strip_prefix('=').unwrap_or(formula);
    let offset = chars.len() - src.chars().count();
    let mut written = Vec::new();
    for reference in references(src) {
        match reference {
            Reference::Cell(w) => written.push(w),
            Reference::Range(a, b) => written.extend([a, b]),
        }
    }
    written.sort_by_key(|w| std::cmp::Reverse(w.span(axis).start));
    for w in written.iter().filter(|w| !w.fixed(axis)) {
        let span = w.span(axis);
        let name = axis.name(w.cell.along(axis) + 1);
        chars.splice(span.start + offset..span.end + offset, name.chars());
    }
    chars.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(s: &str) -> CellRef {
        CellRef::parse(s).unwrap()
    }

    #[test]
    fn cell_refs() {
        assert_eq!(r("A1"), CellRef { col: 0, row: 0 });
        assert_eq!(r("d2"), CellRef { col: 3, row: 1 });
        assert_eq!(r("$AA$10"), CellRef { col: 26, row: 9 });
        assert_eq!(r("AB3").to_string(), "AB3");
        for bad in ["A0", "A", "1", "A1B", "SUM"] {
            assert_eq!(CellRef::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn column_names() {
        assert_eq!(column_name(0), "A");
        assert_eq!(column_name(25), "Z");
        assert_eq!(column_name(26), "AA");
        assert_eq!(column_name(701), "ZZ");
        assert_eq!(column_name(702), "AAA");
    }

    #[test]
    fn precedence() {
        let e = parse("D2+E2*2").unwrap();
        assert_eq!(
            e,
            Expr::Binary(
                Op::Add,
                Box::new(Expr::Ref(r("D2"))),
                Box::new(Expr::Binary(
                    Op::Mul,
                    Box::new(Expr::Ref(r("E2"))),
                    Box::new(Expr::Number(2.0))
                )),
            )
        );
    }

    #[test]
    fn functions_and_ranges() {
        assert_eq!(
            parse("sum(A1:A3; 4)").unwrap(),
            Expr::Call(
                "SUM".into(),
                vec![Expr::Range(r("A1"), r("A3")), Expr::Number(4.0)]
            )
        );
        assert_eq!(parse("PI()").unwrap(), Expr::Call("PI".into(), vec![]));
    }

    #[test]
    fn amounts_of_money() {
        assert_eq!(
            parse("A1-£5.50").unwrap(),
            Expr::Binary(
                Op::Sub,
                Box::new(Expr::Ref(r("A1"))),
                Box::new(Expr::Money(5.5))
            )
        );
        assert_eq!(parse("-£2").unwrap(), Expr::Neg(Box::new(Expr::Money(2.0))));
        assert!(parse("£").unwrap_err().contains("needs an amount"));
        assert!(parse("£A1").is_err());
    }

    #[test]
    fn percentages() {
        assert_eq!(
            parse("B2*5%").unwrap(),
            Expr::Binary(
                Op::Mul,
                Box::new(Expr::Ref(r("B2"))),
                Box::new(Expr::Percent(0.05))
            )
        );
        assert_eq!(parse("2.25%").unwrap(), Expr::Percent(0.0225));
        assert!(parse("£5%").is_err());
        assert!(parse("B2%").is_err());
        assert!(parse("5%%").is_err());
    }

    #[test]
    fn comparisons_and_words() {
        let cmp = |c, l, r| Expr::Compare(c, Box::new(l), Box::new(r));
        assert_eq!(
            parse("IF(D3>0,\"owes\",\"paid\")").unwrap(),
            Expr::Call(
                "IF".into(),
                vec![
                    cmp(Cmp::Gt, Expr::Ref(r("D3")), Expr::Number(0.0)),
                    Expr::Text("owes".into()),
                    Expr::Text("paid".into()),
                ]
            )
        );
        let sub = Expr::Binary(
            Op::Sub,
            Box::new(Expr::Ref(r("B2"))),
            Box::new(Expr::Ref(r("C2"))),
        );
        assert_eq!(
            parse("B2-C2>=0").unwrap(),
            cmp(Cmp::Ge, sub, Expr::Number(0.0))
        );
        for (src, c) in [
            ("A1=1", Cmp::Eq),
            ("A1<>1", Cmp::Ne),
            ("A1<1", Cmp::Lt),
            ("A1<=1", Cmp::Le),
            ("A1>1", Cmp::Gt),
            ("A1>=1", Cmp::Ge),
        ] {
            assert_eq!(
                parse(src).unwrap(),
                cmp(c, Expr::Ref(r("A1")), Expr::Number(1.0)),
                "{src}"
            );
        }
        assert!(parse("A1> =1").is_err());
        assert_eq!(
            parse("\"say \"\"hi\"\"\"").unwrap(),
            Expr::Text("say \"hi\"".into())
        );
        assert_eq!(parse("\"\"").unwrap(), Expr::Text(String::new()));
        assert!(parse("(A1>0)").is_ok());
        assert!(parse("1<2<3").unwrap_err().contains("one comparison"));
        assert!(parse("\"owes").unwrap_err().contains("isn't closed"));
        assert!(parse("A1>").is_err());
        assert!(parse("A1==1").is_err());
    }

    #[test]
    fn errors() {
        assert!(parse("").is_err());
        assert!(parse("1+").is_err());
        assert!(parse("(1+2").is_err());
        assert!(parse("1+2)").is_err());
        assert!(parse("total+1").is_err());
        assert!(parse("1 # 2").is_err());
        assert!(parse("SUM(A1:)").is_err());
    }

    #[test]
    fn finds_references_and_where_their_row_numbers_are() {
        let found = |src: &str| -> Vec<String> {
            let chars: Vec<char> = src.chars().collect();
            let show = |w: &Written| {
                let digits: String = chars[w.row_digits.clone()].iter().collect();
                let letters: String = chars[w.col_letters.clone()].iter().collect();
                let fixed = if w.row_fixed { " fixed" } else { "" };
                let col_fixed = if w.col_fixed { "fixed " } else { "" };
                format!("{} {col_fixed}{letters} {digits}{fixed}", w.cell)
            };
            references(src)
                .iter()
                .map(|r| match r {
                    Reference::Cell(w) => show(w),
                    Reference::Range(a, b) => format!("{} : {}", show(a), show(b)),
                })
                .collect()
        };
        assert_eq!(found("D2-E2"), ["D2 D 2", "E2 E 2"]);
        assert_eq!(
            found("SUM($D$2 : d7, F$10, $B3, $AB$12)"),
            [
                "D2 fixed D 2 fixed : D7 d 7",
                "F10 F 10 fixed",
                "B3 fixed B 3",
                "AB12 fixed AB 12 fixed"
            ]
        );
        assert_eq!(
            found("SUMIF(C2:C13,\"A1\",D2:D13)+LOG10 (A3)+1e3+2A4"),
            ["C2 C 2 : C13 C 13", "D2 D 2 : D13 D 13", "A3 A 3", "A4 A 4"]
        );
        assert_eq!(
            found("IF(£5>B2,\"say \"\"B3\"\"\",B4)"),
            ["B2 B 2", "B4 B 4"]
        );
        // Broken formulas still give their references.
        assert_eq!(found("SUM(D2:D13"), ["D2 D 2 : D13 D 13"]);
        assert_eq!(found("A1: +B2"), ["A1 A 1", "B2 B 2"]);
        assert_eq!(found("B5&\"owes"), ["B5 B 5"]);
        assert_eq!(found("total+A0"), Vec::<String>::new());
    }

    #[test]
    fn moves_formulas_down_or_across() {
        assert_eq!(moved_on("=D5+E5", Axis::Row), "=D6+E6");
        assert_eq!(moved_on("=B5/B$12+$A5", Axis::Row), "=B6/B$12+$A6");
        assert_eq!(moved_on("=B5/B$12+$A5", Axis::Col), "=C5/C$12+$A5");
        assert_eq!(moved_on("= sum(z1:AZ9)", Axis::Col), "= sum(AA1:BA9)");
        assert_eq!(moved_on("=SUM(A1:A9", Axis::Row), "=SUM(A2:A10");
    }
}
