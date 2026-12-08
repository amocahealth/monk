//! The expression language of Obsidian Bases filters and formulas, the
//! subset Monk supports: literals, `note.x` / bare `x` / `note["x"]`,
//! `file.*`, `formula.x`, `== != < <= > >=`, `&& || !`, `+ - * / %`,
//! `file.hasTag/inFolder/hasLink/hasProperty`, common string and list
//! methods, and `today() now() date() if() number() list()`.
//!
//! Anything else is an error, so a view never shows rows filtered by an
//! expression Monk misread.

use std::collections::HashMap;

use monk_core::Note;
use serde_json::{Number, Value};

use crate::resolve::link_key;

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{0}")]
pub struct ExprError(pub String);

fn err<T>(msg: impl Into<String>) -> Result<T, ExprError> {
    Err(ExprError(msg.into()))
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Lit(Value),
    Ident(String),
    Member(Box<Expr>, String),
    Index(Box<Expr>, Box<Expr>),
    Call(Box<Expr>, Vec<Expr>),
    Unary(char, Box<Expr>),
    Binary(String, Box<Expr>, Box<Expr>),
}

// ---------------------------------------------------------------- parsing

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Ident(String),
    Op(String),
}

fn lex(src: &str) -> Result<Vec<Tok>, ExprError> {
    let chars: Vec<char> = src.chars().collect();
    let mut toks = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == '"' || c == '\'' {
            let mut s = String::new();
            i += 1;
            loop {
                match chars.get(i) {
                    None => return err(format!("unclosed string in `{src}`")),
                    Some('\\') => {
                        let e = chars.get(i + 1).copied().unwrap_or('\\');
                        s.push(match e {
                            'n' => '\n',
                            't' => '\t',
                            e => e,
                        });
                        i += 2;
                    }
                    Some(&q) if q == c => {
                        i += 1;
                        break;
                    }
                    Some(&ch) => {
                        s.push(ch);
                        i += 1;
                    }
                }
            }
            toks.push(Tok::Str(s));
        } else if c.is_ascii_digit() {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                // `1.toFixed` is not a thing; a dot followed by a letter ends the number.
                if chars[i] == '.' && !chars.get(i + 1).is_some_and(char::is_ascii_digit) {
                    break;
                }
                i += 1;
            }
            let text: String = chars[start..i].iter().collect();
            toks.push(Tok::Num(
                text.parse()
                    .map_err(|_| ExprError(format!("bad number {text}")))?,
            ));
        } else if c.is_alphabetic() || c == '_' || c == '$' {
            let start = i;
            while i < chars.len()
                && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '$')
            {
                i += 1;
            }
            toks.push(Tok::Ident(chars[start..i].iter().collect()));
        } else {
            let two: String = chars[i..(i + 2).min(chars.len())].iter().collect();
            if ["==", "!=", "<=", ">=", "&&", "||"].contains(&two.as_str()) {
                toks.push(Tok::Op(two));
                i += 2;
            } else if "<>!+-*/%().,[]".contains(c) {
                toks.push(Tok::Op(c.to_string()));
                i += 1;
            } else {
                return err(format!("unexpected `{c}` in `{src}`"));
            }
        }
    }
    Ok(toks)
}

pub fn parse(src: &str) -> Result<Expr, ExprError> {
    let toks = lex(src)?;
    let mut p = Parser { toks, pos: 0 };
    let e = p.or()?;
    if p.pos != p.toks.len() {
        return err(format!(
            "unexpected text after position {} in `{src}`",
            p.pos
        ));
    }
    Ok(e)
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
}

impl Parser {
    fn peek_op(&self, ops: &[&str]) -> Option<String> {
        match self.toks.get(self.pos) {
            Some(Tok::Op(o)) if ops.contains(&o.as_str()) => Some(o.clone()),
            _ => None,
        }
    }
    fn expect(&mut self, op: &str) -> Result<(), ExprError> {
        if self.peek_op(&[op]).is_some() {
            self.pos += 1;
            Ok(())
        } else {
            err(format!("expected `{op}`"))
        }
    }
    fn binary(
        &mut self,
        ops: &[&str],
        next: fn(&mut Self) -> Result<Expr, ExprError>,
    ) -> Result<Expr, ExprError> {
        let mut left = next(self)?;
        while let Some(op) = self.peek_op(ops) {
            self.pos += 1;
            let right = next(self)?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }
    fn or(&mut self) -> Result<Expr, ExprError> {
        self.binary(&["||"], Self::and)
    }
    fn and(&mut self) -> Result<Expr, ExprError> {
        self.binary(&["&&"], Self::cmp)
    }
    fn cmp(&mut self) -> Result<Expr, ExprError> {
        self.binary(&["==", "!=", "<", "<=", ">", ">="], Self::add)
    }
    fn add(&mut self) -> Result<Expr, ExprError> {
        self.binary(&["+", "-"], Self::mul)
    }
    fn mul(&mut self) -> Result<Expr, ExprError> {
        self.binary(&["*", "/", "%"], Self::unary)
    }
    fn unary(&mut self) -> Result<Expr, ExprError> {
        if let Some(op) = self.peek_op(&["!", "-"]) {
            self.pos += 1;
            let c = op.chars().next().unwrap();
            return Ok(Expr::Unary(c, Box::new(self.unary()?)));
        }
        self.postfix()
    }
    fn postfix(&mut self) -> Result<Expr, ExprError> {
        let mut e = self.primary()?;
        loop {
            if self.peek_op(&["."]).is_some() {
                self.pos += 1;
                match self.toks.get(self.pos) {
                    Some(Tok::Ident(name)) => {
                        e = Expr::Member(Box::new(e), name.clone());
                        self.pos += 1;
                    }
                    _ => return err("expected a name after `.`"),
                }
            } else if self.peek_op(&["("]).is_some() {
                self.pos += 1;
                let mut args = Vec::new();
                if self.peek_op(&[")"]).is_none() {
                    loop {
                        args.push(self.or()?);
                        if self.peek_op(&[","]).is_some() {
                            self.pos += 1;
                        } else {
                            break;
                        }
                    }
                }
                self.expect(")")?;
                e = Expr::Call(Box::new(e), args);
            } else if self.peek_op(&["["]).is_some() {
                self.pos += 1;
                let idx = self.or()?;
                self.expect("]")?;
                e = Expr::Index(Box::new(e), Box::new(idx));
            } else {
                return Ok(e);
            }
        }
    }
    fn primary(&mut self) -> Result<Expr, ExprError> {
        let tok = self.toks.get(self.pos).cloned();
        self.pos += 1;
        match tok {
            Some(Tok::Num(n)) => Ok(Expr::Lit(num(n))),
            Some(Tok::Str(s)) => Ok(Expr::Lit(Value::String(s))),
            Some(Tok::Ident(id)) => Ok(match id.as_str() {
                "true" => Expr::Lit(Value::Bool(true)),
                "false" => Expr::Lit(Value::Bool(false)),
                "null" => Expr::Lit(Value::Null),
                _ => Expr::Ident(id),
            }),
            Some(Tok::Op(o)) if o == "(" => {
                let e = self.or()?;
                self.expect(")")?;
                Ok(e)
            }
            Some(Tok::Op(o)) if o == "[" => {
                let mut items = Vec::new();
                if self.peek_op(&["]"]).is_none() {
                    loop {
                        items.push(self.or()?);
                        if self.peek_op(&[","]).is_some() {
                            self.pos += 1;
                        } else {
                            break;
                        }
                    }
                }
                self.expect("]")?;
                Ok(Expr::Call(Box::new(Expr::Ident("list".into())), items))
            }
            other => err(format!("unexpected {other:?}")),
        }
    }
}

fn num(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 9e15 {
        Value::Number(Number::from(n as i64))
    } else {
        Number::from_f64(n).map_or(Value::Null, Value::Number)
    }
}

// ------------------------------------------------------------- evaluation

/// What an expression is evaluated against: one note, the vault's formulas,
/// and the clock.
pub struct Ctx<'a> {
    pub note: &'a Note,
    pub formulas: &'a HashMap<String, Expr>,
    /// Today as `YYYY-MM-DD` and now as epoch milliseconds (local time).
    pub today: &'a str,
    pub now_ms: i64,
    pub depth: usize,
}

/// A value during evaluation. Dates are epoch milliseconds.
#[derive(Debug, Clone, PartialEq)]
enum V {
    J(Value),
    Date(i64),
    File,
    NoteObj,
}

impl Ctx<'_> {
    pub fn eval(&self, e: &Expr) -> Result<Value, ExprError> {
        Ok(match self.ev(e)? {
            V::J(v) => v,
            V::Date(ms) => Value::String(date_string(ms)),
            V::File => Value::String(self.note.path.clone()),
            V::NoteObj => self.note.frontmatter.clone(),
        })
    }

    pub fn truthy(&self, e: &Expr) -> Result<bool, ExprError> {
        Ok(truthy(&self.ev(e)?))
    }

    /// The value of a property key as written in a view's `order`:
    /// `file.name`, `note.status`, `status` or `formula.x`.
    pub fn property(&self, key: &str) -> Result<Value, ExprError> {
        let e = match key.split_once('.') {
            Some(("file" | "note" | "formula", rest)) => Expr::Member(
                Box::new(Expr::Ident(key.split('.').next().unwrap().into())),
                rest.into(),
            ),
            _ => Expr::Member(Box::new(Expr::Ident("note".into())), key.into()),
        };
        self.eval(&e)
    }

    fn ev(&self, e: &Expr) -> Result<V, ExprError> {
        match e {
            Expr::Lit(v) => Ok(V::J(v.clone())),
            Expr::Ident(id) => match id.as_str() {
                "file" => Ok(V::File),
                "note" => Ok(V::NoteObj),
                "this" => Ok(V::J(Value::Null)),
                "formula" => err("`formula` needs a name: formula.x"),
                // A bare name is a note property.
                name => Ok(V::J(self.fm(name))),
            },
            Expr::Member(obj, name) => self.member(obj, name),
            Expr::Index(obj, idx) => {
                let idx = self.ev(idx)?;
                match (self.ev(obj)?, idx) {
                    (V::NoteObj, V::J(Value::String(k))) => Ok(V::J(self.fm(&k))),
                    (V::J(Value::Array(a)), V::J(Value::Number(n))) => Ok(V::J(
                        n.as_u64()
                            .and_then(|i| a.get(i as usize).cloned())
                            .unwrap_or(Value::Null),
                    )),
                    (V::J(Value::Object(m)), V::J(Value::String(k))) => {
                        Ok(V::J(m.get(&k).cloned().unwrap_or(Value::Null)))
                    }
                    _ => Ok(V::J(Value::Null)),
                }
            }
            Expr::Call(callee, args) => self.call(callee, args),
            Expr::Unary('!', x) => Ok(V::J(Value::Bool(!truthy(&self.ev(x)?)))),
            Expr::Unary(_, x) => match as_f64(&self.ev(x)?) {
                Some(n) => Ok(V::J(num(-n))),
                None => Ok(V::J(Value::Null)),
            },
            Expr::Binary(op, a, b) => self.binary(op, a, b),
        }
    }

    fn fm(&self, key: &str) -> Value {
        self.note
            .frontmatter
            .get(key)
            .cloned()
            .unwrap_or(Value::Null)
    }

    fn member(&self, obj: &Expr, name: &str) -> Result<V, ExprError> {
        if let Expr::Ident(id) = obj
            && id == "formula"
        {
            let f = self
                .formulas
                .get(name)
                .ok_or_else(|| ExprError(format!("no formula named {name}")))?;
            if self.depth > 16 {
                return err("formulas refer to each other in a loop");
            }
            let inner = Ctx {
                depth: self.depth + 1,
                ..*self
            };
            return inner.ev(f);
        }
        let n = self.note;
        Ok(match (self.ev(obj)?, name) {
            (V::File, "name") => V::J(Value::String(file_name(&n.path).to_owned())),
            (V::File, "basename") => V::J(Value::String(n.id.basename().to_owned())),
            (V::File, "path") => V::J(Value::String(n.path.clone())),
            (V::File, "folder") => V::J(Value::String(
                n.path.rsplit_once('/').map_or("", |(f, _)| f).to_owned(),
            )),
            (V::File, "ext") => V::J(Value::String(
                n.path.rsplit_once('.').map_or("", |(_, e)| e).to_owned(),
            )),
            (V::File, "tags") => V::J(Value::Array(
                n.tags
                    .iter()
                    .map(|t| Value::String(format!("#{t}")))
                    .collect(),
            )),
            (V::File, "links") => V::J(Value::Array(
                n.links
                    .iter()
                    .map(|l| Value::String(l.target.clone()))
                    .collect(),
            )),
            (V::File, "properties") => V::NoteObj,
            (V::File, "mtime" | "ctime") => match n.mtime {
                Some(ms) => V::Date(ms),
                None => V::J(Value::Null),
            },
            (V::File, "size") => V::J(Value::from(n.body.len())),
            (V::File, other) => return err(format!("file.{other} is not supported")),
            (V::NoteObj, key) => V::J(self.fm(key)),
            (v, "length") => match v {
                V::J(Value::String(s)) => V::J(Value::from(s.chars().count())),
                V::J(Value::Array(a)) => V::J(Value::from(a.len())),
                _ => V::J(Value::Null),
            },
            (V::Date(ms), part) => {
                let s = date_string(ms);
                let pick = |r: std::ops::Range<usize>| {
                    V::J(
                        s.get(r)
                            .and_then(|x| x.parse::<i64>().ok())
                            .map_or(Value::Null, Value::from),
                    )
                };
                match part {
                    "year" => pick(0..4),
                    "month" => pick(5..7),
                    "day" => pick(8..10),
                    _ => return err(format!("date.{part} is not supported")),
                }
            }
            (V::J(Value::Object(m)), key) => V::J(m.get(key).cloned().unwrap_or(Value::Null)),
            (_, _) => V::J(Value::Null),
        })
    }

    fn call(&self, callee: &Expr, args: &[Expr]) -> Result<V, ExprError> {
        let vals = || -> Result<Vec<V>, ExprError> { args.iter().map(|a| self.ev(a)).collect() };
        let strs = || -> Result<Vec<String>, ExprError> {
            Ok(vals()?.iter().filter_map(as_str).collect())
        };
        match callee {
            Expr::Ident(f) => match f.as_str() {
                "today" => Ok(V::Date(parse_date(self.today).unwrap_or(self.now_ms))),
                "now" => Ok(V::Date(self.now_ms)),
                "date" => Ok(vals()?
                    .first()
                    .and_then(to_date)
                    .map_or(V::J(Value::Null), V::Date)),
                "number" => Ok(V::J(
                    vals()?.first().and_then(as_f64).map_or(Value::Null, num),
                )),
                "list" => {
                    let vs = vals()?;
                    Ok(V::J(match vs.as_slice() {
                        [V::J(Value::Array(a))] => Value::Array(a.clone()),
                        vs => Value::Array(vs.iter().map(|v| plain(v.clone())).collect()),
                    }))
                }
                "if" => {
                    let cond = args
                        .first()
                        .map(|a| self.truthy(a))
                        .transpose()?
                        .unwrap_or(false);
                    match (cond, args.get(1), args.get(2)) {
                        (true, Some(a), _) | (false, _, Some(a)) => self.ev(a),
                        _ => Ok(V::J(Value::Null)),
                    }
                }
                other => err(format!("function {other}() is not supported")),
            },
            Expr::Member(obj, method) => {
                let target = self.ev(obj)?;
                let n = self.note;
                if target == V::File {
                    return Ok(V::J(Value::Bool(match method.as_str() {
                        "hasTag" => strs()?.iter().any(|t| {
                            let t = t.trim_start_matches('#').to_lowercase();
                            n.tags
                                .iter()
                                .any(|have| *have == t || have.starts_with(&format!("{t}/")))
                        }),
                        "inFolder" => strs()?.iter().any(|f| {
                            let f = f.trim_matches('/');
                            f.is_empty() || n.path.starts_with(&format!("{f}/"))
                        }),
                        "hasLink" => strs()?.iter().any(|x| {
                            let want = link_key(x.trim_start_matches("[[").trim_end_matches("]]"));
                            n.links.iter().any(|l| {
                                let have = link_key(&l.target);
                                have == want || have.rsplit('/').next() == want.rsplit('/').next()
                            })
                        }),
                        "hasProperty" => strs()?.iter().any(|p| n.frontmatter.get(p).is_some()),
                        other => return err(format!("file.{other}() is not supported")),
                    })));
                }
                let args = vals()?;
                method_call(target, method, &args)
            }
            _ => err("only functions and methods can be called"),
        }
    }

    fn binary(&self, op: &str, a: &Expr, b: &Expr) -> Result<V, ExprError> {
        if op == "&&" {
            return Ok(V::J(Value::Bool(self.truthy(a)? && self.truthy(b)?)));
        }
        if op == "||" {
            return Ok(V::J(Value::Bool(self.truthy(a)? || self.truthy(b)?)));
        }
        let (x, y) = (self.ev(a)?, self.ev(b)?);
        Ok(match op {
            "==" => V::J(Value::Bool(equal(&x, &y))),
            "!=" => V::J(Value::Bool(!equal(&x, &y))),
            "<" | "<=" | ">" | ">=" => V::J(Value::Bool(match compare(&x, &y) {
                Some(o) => match op {
                    "<" => o.is_lt(),
                    "<=" => o.is_le(),
                    ">" => o.is_gt(),
                    _ => o.is_ge(),
                },
                None => false,
            })),
            "+" | "-" => match (&x, &y) {
                (V::Date(ms), d) if parse_duration(d).is_some() => {
                    let d = parse_duration(d).unwrap();
                    V::Date(if op == "+" { ms + d } else { ms - d })
                }
                (V::Date(p), V::Date(q)) if op == "-" => V::J(num((p - q) as f64)),
                (V::J(Value::String(s)), _) if op == "+" => {
                    V::J(Value::String(format!("{s}{}", display(&y))))
                }
                (_, V::J(Value::String(s))) if op == "+" && as_f64(&x).is_none() => {
                    V::J(Value::String(format!("{}{s}", display(&x))))
                }
                _ => arith(op, &x, &y),
            },
            _ => arith(op, &x, &y),
        })
    }
}

fn method_call(target: V, method: &str, args: &[V]) -> Result<V, ExprError> {
    let arg_str = |i: usize| args.get(i).and_then(as_str).unwrap_or_default();
    let b = |x: bool| Ok(V::J(Value::Bool(x)));
    match (&target, method) {
        (V::J(Value::String(s)), "contains") => b(s.contains(&arg_str(0))),
        (V::J(Value::String(s)), "startsWith") => b(s.starts_with(&arg_str(0))),
        (V::J(Value::String(s)), "endsWith") => b(s.ends_with(&arg_str(0))),
        (V::J(Value::String(s)), "lower") => Ok(V::J(Value::String(s.to_lowercase()))),
        (V::J(Value::String(s)), "trim") => Ok(V::J(Value::String(s.trim().to_owned()))),
        (V::J(Value::Array(a)), "contains") => b(args
            .first()
            .is_some_and(|x| a.iter().any(|i| equal(&V::J(i.clone()), x)))),
        (V::J(Value::Array(a)), "containsAny") => b(args
            .iter()
            .any(|x| a.iter().any(|i| equal(&V::J(i.clone()), x)))),
        (V::J(Value::Array(a)), "containsAll") => b(args
            .iter()
            .all(|x| a.iter().any(|i| equal(&V::J(i.clone()), x)))),
        (V::J(Value::Array(a)), "join") => Ok(V::J(Value::String(
            a.iter()
                .map(|i| display(&V::J(i.clone())))
                .collect::<Vec<_>>()
                .join(&args.first().and_then(as_str).unwrap_or_else(|| ",".into())),
        ))),
        (_, "isEmpty") => b(!truthy(&target)),
        (V::J(Value::Number(_)), "toFixed") => {
            let n = as_f64(&target).unwrap_or(0.0);
            let digits = args
                .first()
                .and_then(as_f64)
                .unwrap_or(0.0)
                .clamp(0.0, 20.0) as usize;
            Ok(V::J(Value::String(format!("{n:.digits$}"))))
        }
        (V::J(Value::Number(_)), "round") => {
            let n = as_f64(&target).unwrap_or(0.0);
            let digits = args
                .first()
                .and_then(as_f64)
                .unwrap_or(0.0)
                .clamp(0.0, 15.0) as i32;
            let f = 10f64.powi(digits);
            Ok(V::J(num((n * f).round() / f)))
        }
        (V::Date(ms), "format") => Ok(V::J(Value::String(date_string(*ms)))),
        (V::J(Value::Null), _) => Ok(V::J(Value::Null)),
        _ => err(format!("method .{method}() is not supported here")),
    }
}

fn plain(v: V) -> Value {
    match v {
        V::J(v) => v,
        V::Date(ms) => Value::String(date_string(ms)),
        _ => Value::Null,
    }
}

fn truthy(v: &V) -> bool {
    match v {
        V::J(Value::Null) => false,
        V::J(Value::Bool(b)) => *b,
        V::J(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        V::J(Value::String(s)) => !s.is_empty(),
        V::J(Value::Array(a)) => !a.is_empty(),
        V::J(Value::Object(m)) => !m.is_empty(),
        _ => true,
    }
}

fn as_f64(v: &V) -> Option<f64> {
    match v {
        V::J(Value::Number(n)) => n.as_f64(),
        V::J(Value::String(s)) => s.trim().parse().ok(),
        V::J(Value::Bool(b)) => Some(f64::from(u8::from(*b))),
        V::Date(ms) => Some(*ms as f64),
        _ => None,
    }
}

fn as_str(v: &V) -> Option<String> {
    match v {
        V::J(Value::String(s)) => Some(s.clone()),
        V::J(Value::Number(n)) => Some(n.to_string()),
        V::Date(ms) => Some(date_string(*ms)),
        _ => None,
    }
}

fn display(v: &V) -> String {
    match v {
        V::J(Value::String(s)) => s.clone(),
        V::J(Value::Null) => String::new(),
        V::J(other) => other.to_string(),
        V::Date(ms) => date_string(*ms),
        V::File | V::NoteObj => String::new(),
    }
}

fn to_date(v: &V) -> Option<i64> {
    match v {
        V::Date(ms) => Some(*ms),
        V::J(Value::String(s)) => parse_date(s),
        _ => None,
    }
}

/// Wikilinks in property values compare by the name inside them, so
/// `author == "Frank Herbert"` matches `author: "[[Frank Herbert]]"`.
fn unlink(s: &str) -> &str {
    let s = s.trim();
    match s.strip_prefix("[[").and_then(|r| r.strip_suffix("]]")) {
        Some(inner) => inner.split('|').next().unwrap_or(inner),
        None => s,
    }
}

fn equal(x: &V, y: &V) -> bool {
    match (x, y) {
        (V::Date(_), _) | (_, V::Date(_)) => match (to_date(x), to_date(y)) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        },
        (V::J(Value::String(a)), V::J(Value::String(b))) => unlink(a) == unlink(b),
        (V::J(Value::Number(_)), V::J(Value::String(_)))
        | (V::J(Value::String(_)), V::J(Value::Number(_))) => as_f64(x) == as_f64(y),
        (V::J(Value::Number(_)), V::J(Value::Number(_))) => as_f64(x) == as_f64(y),
        (V::J(a), V::J(b)) => a == b,
        _ => false,
    }
}

fn compare(x: &V, y: &V) -> Option<std::cmp::Ordering> {
    if matches!(x, V::Date(_)) || matches!(y, V::Date(_)) {
        return to_date(x)?.partial_cmp(&to_date(y)?);
    }
    match (x, y) {
        (V::J(Value::String(a)), V::J(Value::String(b))) => {
            match (a.trim().parse::<f64>(), b.trim().parse::<f64>()) {
                (Ok(p), Ok(q)) => p.partial_cmp(&q),
                _ => Some(a.cmp(b)),
            }
        }
        _ => as_f64(x)?.partial_cmp(&as_f64(y)?),
    }
}

fn arith(op: &str, x: &V, y: &V) -> V {
    let (Some(a), Some(b)) = (as_f64(x), as_f64(y)) else {
        return V::J(Value::Null);
    };
    let r = match op {
        "+" => a + b,
        "-" => a - b,
        "*" => a * b,
        "/" if b != 0.0 => a / b,
        "%" if b != 0.0 => a % b,
        _ => return V::J(Value::Null),
    };
    V::J(num(r))
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// `"1 week"`, `"3d"`, `"2 hours"` as milliseconds.
fn parse_duration(v: &V) -> Option<i64> {
    let V::J(Value::String(s)) = v else {
        return None;
    };
    let s = s.trim();
    let split = s.find(|c: char| !(c.is_ascii_digit() || c == '-' || c == '.'))?;
    let (n, unit) = s.split_at(split);
    let n: f64 = n.trim().parse().ok()?;
    let ms = match unit.trim() {
        "y" | "year" | "years" => 365.0 * 86_400_000.0,
        "M" | "month" | "months" => 30.0 * 86_400_000.0,
        "w" | "week" | "weeks" => 7.0 * 86_400_000.0,
        "d" | "day" | "days" => 86_400_000.0,
        "h" | "hour" | "hours" => 3_600_000.0,
        "m" | "minute" | "minutes" => 60_000.0,
        "s" | "second" | "seconds" => 1000.0,
        _ => return None,
    };
    Some((n * ms) as i64)
}

/// `YYYY-MM-DD` (optionally followed by a time) to epoch ms at 00:00 UTC
/// of that day, or with the given `THH:MM`. Day-level comparisons are what
/// views need; time zones do not change which day a date names.
pub fn parse_date(s: &str) -> Option<i64> {
    let s = s.trim();
    let y: i64 = s.get(0..4)?.parse().ok()?;
    if s.get(4..5)? != "-" || s.get(7..8)? != "-" {
        return None;
    }
    let m: i64 = s.get(5..7)?.parse().ok()?;
    let d: i64 = s.get(8..10)?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let mut ms = days_from_civil(y, m, d) * 86_400_000;
    if let Some(t) = s.get(11..16)
        && let (Ok(h), Ok(min)) = (t[0..2].parse::<i64>(), t[3..5].parse::<i64>())
    {
        ms += h * 3_600_000 + min * 60_000;
    }
    Some(ms)
}

pub fn date_string(ms: i64) -> String {
    let (y, m, d) = civil_from_days(ms.div_euclid(86_400_000));
    format!("{y:04}-{m:02}-{d:02}")
}

// Howard Hinnant's civil-date algorithms.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        if m <= 2 {
            yoe + era * 400 + 1
        } else {
            yoe + era * 400
        },
        m,
        d,
    )
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::json;

    use super::*;
    use crate::parse_note;

    fn eval(src: &str, note: &Note) -> Result<Value, ExprError> {
        let formulas: HashMap<String, Expr> = [
            ("ppp".to_owned(), parse("price / pages").unwrap()),
            ("loop".to_owned(), parse("formula.loop + 1").unwrap()),
        ]
        .into();
        let ctx = Ctx {
            note,
            formulas: &formulas,
            today: "2026-12-07",
            now_ms: parse_date("2026-12-07T10:00").unwrap(),
            depth: 0,
        };
        ctx.eval(&parse(src)?)
    }

    fn book() -> Note {
        let mut n = parse_note(
            Path::new("Books/Dune.md"),
            "---\nstatus: reading\nprice: 10\npages: 4\ndue: 2026-12-01\nauthor: \"[[Frank Herbert]]\"\ngenres: [sf, classic]\ntags: [book/fiction]\n---\nSee [[Arrakis]] #sf",
        );
        n.mtime = parse_date("2026-12-05");
        n
    }

    #[test]
    fn filters_like_obsidian() {
        let n = book();
        let t = |s: &str| eval(s, &n).unwrap();
        assert_eq!(t("file.hasTag(\"book\")"), json!(true), "nested tags count");
        assert_eq!(t("file.hasTag(\"#sf\", \"x\")"), json!(true));
        assert_eq!(t("file.inFolder(\"Books\")"), json!(true));
        assert_eq!(t("file.inFolder(\"Book\")"), json!(false));
        assert_eq!(t("file.hasLink(\"Arrakis\")"), json!(true));
        assert_eq!(
            t("file.hasProperty('due') && !file.hasProperty('nope')"),
            json!(true)
        );
        assert_eq!(t("status != \"done\""), json!(true));
        assert_eq!(t("note.status == 'reading'"), json!(true));
        assert_eq!(t("note[\"price\"] > 2.1"), json!(true));
        assert_eq!(t("author == \"Frank Herbert\""), json!(true));
        assert_eq!(t("genres.contains(\"sf\")"), json!(true));
        assert_eq!(t("due < today()"), json!(true));
        assert_eq!(t("file.mtime > now() - \"1 week\""), json!(true));
        assert_eq!(t("file.name"), json!("Dune.md"));
        assert_eq!(
            t("file.basename + \" (\" + file.folder + \")\""),
            json!("Dune (Books)")
        );
        assert_eq!(t("formula.ppp * 2"), json!(5));
        assert_eq!(t("(price / 3).toFixed(2)"), json!("3.33"));
        assert_eq!(t("if(price > 5, \"pricey\", \"cheap\")"), json!("pricey"));
        assert_eq!(t("missing.isEmpty()"), json!(true));
    }

    #[test]
    fn unsupported_is_an_error_not_a_guess() {
        let n = book();
        assert!(eval("file.backlinks", &n).is_err());
        assert!(eval("regexMatch(x)", &n).is_err());
        assert!(eval("formula.loop", &n).is_err());
        assert!(eval("status ==", &n).is_err());
        assert!(eval("a ; b", &n).is_err());
    }

    #[test]
    fn dates_round_trip() {
        for d in ["1970-01-01", "2000-02-29", "2026-12-07", "1969-12-31"] {
            assert_eq!(date_string(parse_date(d).unwrap()), d);
        }
        assert_eq!(parse_date("2026-13-01"), None);
    }
}
