use crate::Error;

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Num(f64),
    X,
    Neg(Box<Expr>),
    Bin(Op, Box<Expr>, Box<Expr>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
}

impl Expr {
    pub fn parse(text: &str) -> Result<Expr, Error> {
        let tokens = tokenize(text)?;
        let mut parser = Parser { tokens, pos: 0 };
        let expr = parser.sum()?;
        if parser.pos != parser.tokens.len() {
            return Err(Error::Formula(format!("unexpected input in {text:?}")));
        }
        Ok(expr)
    }

    pub fn eval(&self, x: f64) -> f64 {
        match self {
            Expr::Num(n) => *n,
            Expr::X => x,
            Expr::Neg(e) => -e.eval(x),
            Expr::Bin(op, a, b) => {
                let (a, b) = (a.eval(x), b.eval(x));
                match op {
                    Op::Add => a + b,
                    Op::Sub => a - b,
                    Op::Mul => a * b,
                    Op::Div => a / b,
                    Op::Pow => a.powf(b),
                }
            }
        }
    }

    fn x_count(&self) -> usize {
        match self {
            Expr::Num(_) => 0,
            Expr::X => 1,
            Expr::Neg(e) => e.x_count(),
            Expr::Bin(_, a, b) => a.x_count() + b.x_count(),
        }
    }

    pub fn invertible(&self) -> bool {
        self.x_count() == 1
    }

    pub fn invert(&self, y: f64) -> Option<f64> {
        if !self.invertible() {
            return None;
        }
        let mut node = self;
        let mut y = y;
        loop {
            match node {
                Expr::X => return Some(y),
                Expr::Num(_) => return None,
                Expr::Neg(e) => {
                    y = -y;
                    node = e;
                }
                Expr::Bin(op, a, b) => {
                    let x_left = a.x_count() == 1;
                    let (inner, k) = if x_left {
                        (a.as_ref(), b.eval(0.0))
                    } else {
                        (b.as_ref(), a.eval(0.0))
                    };
                    y = match (op, x_left) {
                        (Op::Add, _) => y - k,
                        (Op::Sub, true) => y + k,
                        (Op::Sub, false) => k - y,
                        (Op::Mul, _) => y / k,
                        (Op::Div, true) => y * k,
                        (Op::Div, false) => k / y,
                        (Op::Pow, true) => y.powf(1.0 / k),
                        (Op::Pow, false) => y.ln() / k.ln(),
                    };
                    node = inner;
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Num(f64),
    X,
    Op(char),
    Open,
    Close,
}

fn tokenize(text: &str) -> Result<Vec<Token>, Error> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == 'x' || c == 'X' {
            out.push(Token::X);
            i += 1;
        } else if c.is_ascii_digit() || c == '.' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
                let mut j = i + 1;
                if j < chars.len() && (chars[j] == '+' || chars[j] == '-') {
                    j += 1;
                }
                if j < chars.len() && chars[j].is_ascii_digit() {
                    i = j;
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            let s: String = chars[start..i].iter().collect();
            let n = s
                .parse::<f64>()
                .map_err(|_| Error::Formula(format!("bad number {s:?} in {text:?}")))?;
            out.push(Token::Num(n));
        } else if "+-*/^".contains(c) {
            out.push(Token::Op(c));
            i += 1;
        } else if c == '(' {
            out.push(Token::Open);
            i += 1;
        } else if c == ')' {
            out.push(Token::Close);
            i += 1;
        } else {
            return Err(Error::Formula(format!(
                "unsupported character {c:?} in {text:?}"
            )));
        }
    }
    Ok(out)
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn sum(&mut self) -> Result<Expr, Error> {
        let mut left = self.product()?;
        while let Some(Token::Op(c @ ('+' | '-'))) = self.peek() {
            let op = if *c == '+' { Op::Add } else { Op::Sub };
            self.pos += 1;
            let right = self.product()?;
            left = Expr::Bin(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn product(&mut self) -> Result<Expr, Error> {
        let mut left = self.unary()?;
        while let Some(Token::Op(c @ ('*' | '/'))) = self.peek() {
            let op = if *c == '*' { Op::Mul } else { Op::Div };
            self.pos += 1;
            let right = self.unary()?;
            left = Expr::Bin(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr, Error> {
        match self.peek() {
            Some(Token::Op('-')) => {
                self.pos += 1;
                Ok(Expr::Neg(Box::new(self.unary()?)))
            }
            Some(Token::Op('+')) => {
                self.pos += 1;
                self.unary()
            }
            _ => self.power(),
        }
    }

    fn power(&mut self) -> Result<Expr, Error> {
        let base = self.atom()?;
        if let Some(Token::Op('^')) = self.peek() {
            self.pos += 1;
            let exponent = self.unary()?;
            return Ok(Expr::Bin(Op::Pow, Box::new(base), Box::new(exponent)));
        }
        Ok(base)
    }

    fn atom(&mut self) -> Result<Expr, Error> {
        let token = self.peek().cloned();
        self.pos += 1;
        match token {
            Some(Token::Num(n)) => Ok(Expr::Num(n)),
            Some(Token::X) => Ok(Expr::X),
            Some(Token::Open) => {
                let e = self.sum()?;
                if self.peek() != Some(&Token::Close) {
                    return Err(Error::Formula("missing closing bracket".into()));
                }
                self.pos += 1;
                Ok(e)
            }
            _ => Err(Error::Formula("expected a number, x or a bracket".into())),
        }
    }
}
