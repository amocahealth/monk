//! Dataview queries into ` ```base ` blocks (docs/adr/0031): Monk runs
//! no Dataview Query Language, so `monk import dataview` rewrites a
//! vault's ` ```dataview ` blocks once, as reviewed patches, into views
//! both Monk and Obsidian Bases run.
//!
//! Converted: `TABLE [WITHOUT ID] expr [AS name], …`, `LIST [WITHOUT ID]
//! [expr]`, `FROM` (`#tag`, `"folder"`, `[[note]]`, combined with `and`,
//! `or`, `-` and brackets), `WHERE`, `SORT … ASC|DESC`, `GROUP BY` and
//! `LIMIT`, with Dataview's common functions. `TASK`, `CALENDAR`,
//! `FLATTEN`, `rows.…` after a `GROUP BY`, `dataviewjs` and inline
//! `= …` queries are reported and left as they are. Every converted block
//! is parsed again as a base before it is planned, so a block is either
//! converted to a view Monk runs or not touched.

use std::fs;

use monk_core::Note;

use crate::Vault;
use crate::base::parse_base;
use crate::edit::{EditError, Patch};

/// A query that cannot become a base, and why.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Unsupported(pub String);

fn no<T>(msg: impl Into<String>) -> Result<T, Unsupported> {
    Err(Unsupported(msg.into()))
}

// ------------------------------------------------------------ expressions

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(String),
    Str(String),
    Ident(String),
    Link(String),
    Tag(String),
    Op(String),
}

fn lex(src: &str) -> Result<Vec<Tok>, Unsupported> {
    let c: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() {
            i += 1;
        } else if ch == '"' || ch == '\'' {
            let mut s = String::new();
            i += 1;
            loop {
                match c.get(i) {
                    None => return no("a string is not closed"),
                    Some('\\') => {
                        s.push(c.get(i + 1).copied().unwrap_or('\\'));
                        i += 2;
                    }
                    Some(&q) if q == ch => {
                        i += 1;
                        break;
                    }
                    Some(&x) => {
                        s.push(x);
                        i += 1;
                    }
                }
            }
            out.push(Tok::Str(s));
        } else if ch == '[' && c.get(i + 1) == Some(&'[') {
            let start = i + 2;
            let mut j = start;
            while j + 1 < c.len() && !(c[j] == ']' && c[j + 1] == ']') {
                j += 1;
            }
            if j + 1 >= c.len() {
                return no("a [[link]] is not closed");
            }
            out.push(Tok::Link(c[start..j].iter().collect()));
            i = j + 2;
        } else if ch == '#'
            && c.get(i + 1)
                .is_some_and(|x| x.is_alphanumeric() || *x == '_')
        {
            let start = i + 1;
            i = start;
            while i < c.len() && (c[i].is_alphanumeric() || "_-/".contains(c[i])) {
                i += 1;
            }
            out.push(Tok::Tag(c[start..i].iter().collect()));
        } else if ch.is_ascii_digit() {
            let start = i;
            while i < c.len() && (c[i].is_ascii_digit() || c[i] == '.') {
                i += 1;
            }
            out.push(Tok::Num(c[start..i].iter().collect()));
        } else if ch.is_alphabetic() || ch == '_' {
            let start = i;
            while i < c.len()
                && (c[i].is_alphanumeric()
                    || c[i] == '_'
                    // Dataview names may hold dashes (`due-date`); `a - b` is a minus.
                    || (c[i] == '-' && c.get(i + 1).is_some_and(|x| x.is_alphabetic())))
            {
                i += 1;
            }
            out.push(Tok::Ident(c[start..i].iter().collect()));
        } else {
            let two: String = c[i..(i + 2).min(c.len())].iter().collect();
            if ["!=", "<=", ">=", "==", "&&", "||"].contains(&two.as_str()) {
                out.push(Tok::Op(two));
                i += 2;
            } else if "=<>!+-*/%().,[]".contains(ch) {
                out.push(Tok::Op(ch.to_string()));
                i += 1;
            } else {
                return no(format!("`{ch}` is not something Monk can convert"));
            }
        }
    }
    Ok(out)
}

/// A Dataview expression.
#[derive(Debug, Clone, PartialEq)]
enum E {
    Num(String),
    Str(String),
    Lit(&'static str),
    /// `a.b.c`
    Path(Vec<String>),
    Link(String),
    Call(String, Vec<E>),
    Unary(&'static str, Box<E>),
    Bin(&'static str, Box<E>, Box<E>),
    List(Vec<E>),
    Index(Box<E>, Box<E>),
}

struct P {
    t: Vec<Tok>,
    i: usize,
}

impl P {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }

    fn is_op(&self, op: &str) -> bool {
        matches!(self.peek(), Some(Tok::Op(o)) if o == op)
    }

    fn is_word(&self, w: &str) -> bool {
        matches!(self.peek(), Some(Tok::Ident(x)) if x.eq_ignore_ascii_case(w))
    }

    fn expect(&mut self, op: &str) -> Result<(), Unsupported> {
        if self.is_op(op) {
            self.i += 1;
            Ok(())
        } else {
            no(format!("expected `{op}`"))
        }
    }

    fn or(&mut self) -> Result<E, Unsupported> {
        let mut l = self.and()?;
        while self.is_op("||") || self.is_word("or") {
            self.i += 1;
            l = E::Bin("||", Box::new(l), Box::new(self.and()?));
        }
        Ok(l)
    }

    fn and(&mut self) -> Result<E, Unsupported> {
        let mut l = self.cmp()?;
        while self.is_op("&&") || self.is_word("and") {
            self.i += 1;
            l = E::Bin("&&", Box::new(l), Box::new(self.cmp()?));
        }
        Ok(l)
    }

    fn cmp(&mut self) -> Result<E, Unsupported> {
        let l = self.add()?;
        let op = match self.peek() {
            Some(Tok::Op(o)) => match o.as_str() {
                "=" | "==" => "==",
                "!=" => "!=",
                "<" => "<",
                "<=" => "<=",
                ">" => ">",
                ">=" => ">=",
                _ => return Ok(l),
            },
            _ => return Ok(l),
        };
        self.i += 1;
        Ok(E::Bin(op, Box::new(l), Box::new(self.add()?)))
    }

    fn add(&mut self) -> Result<E, Unsupported> {
        let mut l = self.mul()?;
        loop {
            let op = if self.is_op("+") {
                "+"
            } else if self.is_op("-") {
                "-"
            } else {
                return Ok(l);
            };
            self.i += 1;
            l = E::Bin(op, Box::new(l), Box::new(self.mul()?));
        }
    }

    fn mul(&mut self) -> Result<E, Unsupported> {
        let mut l = self.unary()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Op(o)) if o == "*" => "*",
                Some(Tok::Op(o)) if o == "/" => "/",
                Some(Tok::Op(o)) if o == "%" => "%",
                _ => return Ok(l),
            };
            self.i += 1;
            l = E::Bin(op, Box::new(l), Box::new(self.unary()?));
        }
    }

    fn unary(&mut self) -> Result<E, Unsupported> {
        if self.is_op("!") || self.is_word("not") {
            self.i += 1;
            return Ok(E::Unary("!", Box::new(self.unary()?)));
        }
        if self.is_op("-") {
            self.i += 1;
            return Ok(E::Unary("-", Box::new(self.unary()?)));
        }
        self.postfix()
    }

    fn postfix(&mut self) -> Result<E, Unsupported> {
        let mut e = self.atom()?;
        loop {
            if self.is_op(".") {
                self.i += 1;
                let Some(Tok::Ident(name)) = self.peek().cloned() else {
                    return no("a name must follow `.`");
                };
                self.i += 1;
                e = match e {
                    E::Path(mut p) => {
                        p.push(name);
                        E::Path(p)
                    }
                    _ => return no("`.` after something that is not a field"),
                };
            } else if self.is_op("[") {
                self.i += 1;
                let idx = self.or()?;
                self.expect("]")?;
                e = E::Index(Box::new(e), Box::new(idx));
            } else {
                return Ok(e);
            }
        }
    }

    fn atom(&mut self) -> Result<E, Unsupported> {
        let Some(t) = self.peek().cloned() else {
            return no("an expression ends too soon");
        };
        self.i += 1;
        Ok(match t {
            Tok::Num(n) => E::Num(n),
            Tok::Str(s) => E::Str(s),
            Tok::Link(l) => E::Link(l),
            Tok::Tag(t) => E::Str(format!("#{t}")),
            Tok::Op(o) if o == "(" => {
                let e = self.or()?;
                self.expect(")")?;
                e
            }
            Tok::Op(o) if o == "[" => {
                let mut items = Vec::new();
                if !self.is_op("]") {
                    loop {
                        items.push(self.or()?);
                        if self.is_op(",") {
                            self.i += 1;
                        } else {
                            break;
                        }
                    }
                }
                self.expect("]")?;
                E::List(items)
            }
            Tok::Op(o) => return no(format!("unexpected `{o}`")),
            Tok::Ident(w) => match w.to_ascii_lowercase().as_str() {
                "true" => E::Lit("true"),
                "false" => E::Lit("false"),
                "null" => E::Lit("null"),
                _ if self.is_op("(") => {
                    self.i += 1;
                    let mut args = Vec::new();
                    // `date(today)`, `dur(7 days)`: Dataview takes bare words here.
                    let lower = w.to_ascii_lowercase();
                    if lower == "dur" || lower == "date" {
                        let start = self.i;
                        let mut depth = 0;
                        while let Some(t) = self.peek() {
                            match t {
                                Tok::Op(o) if o == "(" => depth += 1,
                                Tok::Op(o) if o == ")" && depth == 0 => break,
                                Tok::Op(o) if o == ")" => depth -= 1,
                                _ => {}
                            }
                            self.i += 1;
                        }
                        let words: Vec<String> = self.t[start..self.i]
                            .iter()
                            .map(|t| match t {
                                Tok::Num(s) | Tok::Ident(s) | Tok::Op(s) => s.clone(),
                                Tok::Str(s) => format!("\"{s}\""),
                                Tok::Link(l) => format!("[[{l}]]"),
                                Tok::Tag(t) => format!("#{t}"),
                            })
                            .collect();
                        self.expect(")")?;
                        return date_call(&lower, &words, &self.t[start..self.i - 1]);
                    }
                    if !self.is_op(")") {
                        loop {
                            args.push(self.or()?);
                            if self.is_op(",") {
                                self.i += 1;
                            } else {
                                break;
                            }
                        }
                    }
                    self.expect(")")?;
                    E::Call(w, args)
                }
                _ => E::Path(vec![w]),
            },
        })
    }
}

/// `date(today)`, `date("2026-01-01")`, `date(field)`, `dur(7 days)`.
fn date_call(name: &str, words: &[String], toks: &[Tok]) -> Result<E, Unsupported> {
    let joined = words.join(" ");
    if name == "dur" {
        let text = joined.trim_matches('"').trim().to_owned();
        return Ok(E::Str(text));
    }
    match joined.trim().to_ascii_lowercase().as_str() {
        "today" => Ok(E::Call("today".into(), vec![])),
        "now" => Ok(E::Call("now".into(), vec![])),
        "tomorrow" => Ok(E::Bin(
            "+",
            Box::new(E::Call("today".into(), vec![])),
            Box::new(E::Str("1 day".into())),
        )),
        "yesterday" => Ok(E::Bin(
            "-",
            Box::new(E::Call("today".into(), vec![])),
            Box::new(E::Str("1 day".into())),
        )),
        "sow" | "eow" | "som" | "eom" | "soy" | "eoy" => {
            no(format!("date({joined}) is not something .base can say"))
        }
        _ => {
            let mut p = P {
                t: toks.to_vec(),
                i: 0,
            };
            let arg = p.or()?;
            if p.i != p.t.len() {
                return no(format!("date({joined}) is not something Monk can convert"));
            }
            Ok(E::Call("date".into(), vec![arg]))
        }
    }
}

fn parse_expr(src: &str) -> Result<E, Unsupported> {
    let mut p = P { t: lex(src)?, i: 0 };
    let e = p.or()?;
    if p.i != p.t.len() {
        return no(format!("could not read `{src}`"));
    }
    Ok(e)
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn simple_name(s: &str) -> bool {
    s.chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_')
        && s.chars().all(|c| c.is_alphanumeric() || c == '_')
}

/// Dataview's `file.*` fields, as Bases names them.
fn file_field(f: &str) -> Result<&'static str, Unsupported> {
    Ok(match f {
        "name" | "link" => "basename",
        "path" => "path",
        "folder" => "folder",
        "ext" => "ext",
        "tags" | "etags" => "tags",
        "outlinks" => "links",
        "mtime" | "mday" => "mtime",
        "ctime" | "cday" => "ctime",
        "size" => "size",
        other => return no(format!("file.{other} has no .base equivalent")),
    })
}

/// The `.base` expression for `e`.
fn emit(e: &E) -> Result<String, Unsupported> {
    Ok(match e {
        E::Num(n) => n.clone(),
        E::Str(s) => quote(s),
        E::Lit(l) => (*l).to_owned(),
        E::Link(l) => quote(&format!("[[{l}]]")),
        E::List(items) => format!(
            "[{}]",
            items
                .iter()
                .map(emit)
                .collect::<Result<Vec<_>, _>>()?
                .join(", ")
        ),
        E::Index(a, b) => format!("{}[{}]", emit(a)?, emit(b)?),
        E::Unary(op, a) => format!("{op}{}", paren(a)?),
        E::Bin(op, a, b) => {
            let p = prec(op);
            let side = |e: &E, right: bool| -> Result<String, Unsupported> {
                let s = emit(e)?;
                Ok(match e {
                    // Brackets only where precedence needs them.
                    E::Bin(inner, ..)
                        if prec(inner) < p
                            || (right
                                && prec(inner) == p
                                && !matches!(*op, "&&" | "||" | "+" | "*")) =>
                    {
                        format!("({s})")
                    }
                    _ => s,
                })
            };
            format!("{} {op} {}", side(a, false)?, side(b, true)?)
        }
        E::Path(p) => path(p)?,
        E::Call(name, args) => call(name, args)?,
    })
}

fn prec(op: &str) -> u8 {
    match op {
        "||" => 1,
        "&&" => 2,
        "==" | "!=" | "<" | "<=" | ">" | ">=" => 3,
        "+" | "-" => 4,
        _ => 5,
    }
}

fn paren(e: &E) -> Result<String, Unsupported> {
    let s = emit(e)?;
    Ok(if matches!(e, E::Bin(..)) {
        format!("({s})")
    } else {
        s
    })
}

fn path(p: &[String]) -> Result<String, Unsupported> {
    let first = p[0].as_str();
    match first {
        "rows" => no("`rows` (after GROUP BY) has no .base equivalent"),
        "file" => match p.get(1) {
            Some(f) => {
                let mut s = format!("file.{}", file_field(f)?);
                for rest in &p[2..] {
                    s.push('.');
                    s.push_str(rest);
                }
                Ok(s)
            }
            None => no("`file` alone has no .base equivalent"),
        },
        "this" => match p.get(1).map(String::as_str) {
            Some("file") => match p.get(2) {
                Some(f) => Ok(format!("this.file.{}", file_field(f)?)),
                None => no("`this.file` alone has no .base equivalent"),
            },
            Some(field) => Ok(format!("this.{}", prop(field))),
            None => Ok("this".into()),
        },
        _ => {
            let mut s = prop(first);
            for rest in &p[1..] {
                s.push('.');
                s.push_str(rest);
            }
            Ok(s)
        }
    }
}

fn prop(name: &str) -> String {
    if simple_name(name) && !["note", "file", "formula", "this"].contains(&name) {
        name.to_owned()
    } else {
        format!("note[{}]", quote(name))
    }
}

fn call(name: &str, args: &[E]) -> Result<String, Unsupported> {
    let a = |i: usize| -> Result<String, Unsupported> {
        args.get(i)
            .map(paren)
            .unwrap_or_else(|| no(format!("{name}() needs more arguments")))
    };
    let n = args.len();
    Ok(match (name.to_ascii_lowercase().as_str(), n) {
        ("today" | "now", 0) => format!("{name}()"),
        ("date", 1) => format!("date({})", emit(&args[0])?),
        ("contains", 2) => format!("{}.contains({})", a(0)?, emit(&args[1])?),
        ("icontains", 2) => format!("{}.lower().contains({}.lower())", a(0)?, a(1)?),
        ("startswith", 2) => format!("{}.startsWith({})", a(0)?, emit(&args[1])?),
        ("endswith", 2) => format!("{}.endsWith({})", a(0)?, emit(&args[1])?),
        ("length", 1) => format!("{}.length", a(0)?),
        ("lower", 1) => format!("{}.lower()", a(0)?),
        ("upper", 1) => format!("{}.upper()", a(0)?),
        ("round", 1) => format!("{}.round()", a(0)?),
        ("string", 1) => format!("{}.toString()", a(0)?),
        ("number", 1) => format!("number({})", emit(&args[0])?),
        ("default", 2) => format!(
            "if({}, {}, {})",
            emit(&args[0])?,
            emit(&args[0])?,
            emit(&args[1])?
        ),
        ("choice", 3) => format!(
            "if({}, {}, {})",
            emit(&args[0])?,
            emit(&args[1])?,
            emit(&args[2])?
        ),
        ("list", _) => format!(
            "list({})",
            args.iter()
                .map(emit)
                .collect::<Result<Vec<_>, _>>()?
                .join(", ")
        ),
        ("min" | "max", 2) => format!(
            "{}({}, {})",
            name.to_ascii_lowercase(),
            emit(&args[0])?,
            emit(&args[1])?
        ),
        (other, _) => {
            return no(format!(
                "{other}() with {n} argument(s) has no .base equivalent"
            ));
        }
    })
}

/// `FROM` sources: `#tag`, `"folder"`, `[[note]]` (notes linking to it),
/// with `and`, `or`, `-` and brackets.
fn source(src: &str) -> Result<String, Unsupported> {
    struct S {
        t: Vec<Tok>,
        i: usize,
    }
    impl S {
        fn word(&self, w: &str) -> bool {
            matches!(self.t.get(self.i), Some(Tok::Ident(x)) if x.eq_ignore_ascii_case(w))
        }
        fn op(&self, o: &str) -> bool {
            matches!(self.t.get(self.i), Some(Tok::Op(x)) if x == o)
        }
        fn or(&mut self) -> Result<String, Unsupported> {
            let mut parts = vec![self.and()?];
            while self.word("or") {
                self.i += 1;
                parts.push(self.and()?);
            }
            Ok(if parts.len() == 1 {
                parts.remove(0)
            } else {
                format!("({})", parts.join(" || "))
            })
        }
        fn and(&mut self) -> Result<String, Unsupported> {
            let mut parts = vec![self.one()?];
            while self.word("and") {
                self.i += 1;
                parts.push(self.one()?);
            }
            Ok(if parts.len() == 1 {
                parts.remove(0)
            } else {
                format!("({})", parts.join(" && "))
            })
        }
        fn one(&mut self) -> Result<String, Unsupported> {
            let t = self.t.get(self.i).cloned();
            self.i += 1;
            Ok(match t {
                Some(Tok::Op(o)) if o == "-" || o == "!" => format!("!{}", self.one()?),
                Some(Tok::Op(o)) if o == "(" => {
                    let s = self.or()?;
                    if !self.op(")") {
                        return no("a bracket in FROM is not closed");
                    }
                    self.i += 1;
                    s
                }
                Some(Tok::Tag(t)) => format!("file.hasTag({})", quote(&t)),
                Some(Tok::Str(f)) => {
                    let f = f.trim_end_matches(".md");
                    format!(
                        "(file.inFolder({q}) || file.path == {p})",
                        q = quote(f),
                        p = quote(&format!("{f}.md"))
                    )
                }
                Some(Tok::Link(l)) if l.is_empty() || l == "#" => {
                    "file.hasLink(this.file.basename)".to_owned()
                }
                Some(Tok::Link(l)) => {
                    let target = l.split(['|', '#']).next().unwrap_or(&l).trim();
                    format!("file.hasLink({})", quote(target))
                }
                Some(Tok::Ident(w)) if w.eq_ignore_ascii_case("outgoing") => {
                    return no("FROM outgoing(...) has no .base equivalent");
                }
                other => return no(format!("FROM cannot read {other:?}")),
            })
        }
    }
    let mut s = S { t: lex(src)?, i: 0 };
    let out = s.or()?;
    if s.i != s.t.len() {
        return no(format!("FROM cannot read `{src}`"));
    }
    Ok(out)
}

// ------------------------------------------------------------ the query

/// Split a query into its commands: the keyword and the text after it.
fn commands(dql: &str) -> Result<Vec<(String, String)>, Unsupported> {
    const KEYWORDS: &[&str] = &[
        "TABLE", "LIST", "TASK", "CALENDAR", "FROM", "WHERE", "SORT", "GROUP BY", "FLATTEN",
        "LIMIT",
    ];
    // Find keywords at word starts, outside strings and links.
    let chars: Vec<char> = dql.chars().collect();
    let mut cuts: Vec<(usize, &str)> = Vec::new();
    let mut i = 0;
    let mut quote: Option<char> = None;
    let mut link = false;
    while i < chars.len() {
        let c = chars[i];
        if let Some(q) = quote {
            if c == '\\' {
                i += 2;
                continue;
            }
            if c == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if link {
            if c == ']' && chars.get(i + 1) == Some(&']') {
                link = false;
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }
        if c == '"' || c == '\'' {
            quote = Some(c);
        } else if c == '[' && chars.get(i + 1) == Some(&'[') {
            link = true;
        } else if (i == 0
            || !chars[i - 1].is_alphanumeric() && chars[i - 1] != '_' && chars[i - 1] != '.')
            && let Some(k) = KEYWORDS.iter().find(|k| {
                let n = k.chars().count();
                let word: String = chars[i..(i + n).min(chars.len())].iter().collect();
                // `GROUP BY` may have any space between the words.
                let word = if **k == "GROUP BY" {
                    let rest: String = chars[i..].iter().collect();
                    let mut w = rest.split_whitespace();
                    match (w.next(), w.next()) {
                        (Some(a), Some(b))
                            if a.eq_ignore_ascii_case("group")
                                && b.to_ascii_lowercase().starts_with("by") =>
                        {
                            "GROUP BY".to_owned()
                        }
                        _ => String::new(),
                    }
                } else {
                    word
                };
                word.eq_ignore_ascii_case(k)
                    && chars
                        .get(i + if **k == "GROUP BY" { 5 } else { n })
                        .is_none_or(|c| !c.is_alphanumeric() && *c != '_')
            })
        {
            cuts.push((i, k));
        }
        i += 1;
    }
    let starts = dql
        .char_indices()
        .find(|(_, c)| !c.is_whitespace())
        .map_or(0, |(i, _)| dql[..i].chars().count());
    if !cuts
        .first()
        .is_some_and(|(at, k)| *at == starts && ["TABLE", "LIST", "TASK", "CALENDAR"].contains(k))
    {
        return no("a query starts with TABLE, LIST, TASK or CALENDAR");
    }
    let mut out = Vec::new();
    for (n, (at, k)) in cuts.iter().enumerate() {
        let end = cuts.get(n + 1).map_or(chars.len(), |c| c.0);
        let mut body: String = chars[*at..end].iter().collect();
        if *k == "GROUP BY" {
            // Drop `group` and `by`, whatever the spacing.
            let lower = body.to_ascii_lowercase();
            let by = lower.find("by").unwrap_or(5) + 2;
            body = body[by..].to_owned();
        } else {
            body = body[k.len()..].to_owned();
        }
        out.push(((*k).to_owned(), body.trim().to_owned()));
    }
    Ok(out)
}

/// Split `a, b("x, y"), c` on its top-level commas.
fn split_commas(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut depth, mut quote) = (0i32, None::<char>);
    for c in s.chars() {
        match quote {
            Some(q) => {
                cur.push(c);
                if c == q {
                    quote = None;
                }
                continue;
            }
            None if c == '"' || c == '\'' => quote = Some(c),
            None if "([".contains(c) => depth += 1,
            None if ")]".contains(c) => depth -= 1,
            None if c == ',' && depth == 0 => {
                out.push(cur.trim().to_owned());
                cur.clear();
                continue;
            }
            None => {}
        }
        cur.push(c);
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_owned());
    }
    out
}

/// `expr AS "Name"` → (expr, name).
fn split_as(s: &str) -> (String, Option<String>) {
    let lower = s.to_ascii_lowercase();
    if let Some(at) = lower.rfind(" as ") {
        let (e, name) = (&s[..at], s[at + 4..].trim());
        let in_string = e.matches('"').count() % 2 == 1;
        if !in_string && !name.is_empty() {
            return (
                e.trim().to_owned(),
                Some(name.trim_matches(['"', '\'']).to_owned()),
            );
        }
    }
    (s.trim().to_owned(), None)
}

/// What one converted query becomes.
#[derive(Default)]
struct Out {
    filters: Vec<String>,
    formulas: Vec<(String, String)>,
    display: Vec<(String, String)>,
    order: Vec<String>,
    sort: Vec<(String, &'static str)>,
    group: Option<String>,
    limit: Option<usize>,
    kind: &'static str,
}

impl Out {
    /// The base key a column or sort names: a property or file field as
    /// itself, anything else as a formula.
    fn key(&mut self, src: &str, label: Option<&str>) -> Result<String, Unsupported> {
        let e = parse_expr(src)?;
        let text = emit(&e)?;
        let key = match &e {
            E::Path(p) if p[0] == "file" && p.len() == 2 => text.clone(),
            E::Path(p) if p.len() == 1 => crate::base::canonical(&text),
            _ => {
                if let Some((name, _)) = self.formulas.iter().find(|(_, t)| *t == text) {
                    format!("formula.{name}")
                } else {
                    let name = format!("col{}", self.formulas.len() + 1);
                    self.formulas.push((name.clone(), text));
                    if label.is_none() {
                        self.display
                            .push((format!("formula.{name}"), src.to_owned()));
                    }
                    format!("formula.{name}")
                }
            }
        };
        if let Some(l) = label {
            self.display.retain(|(k, _)| *k != key);
            self.display.push((key.clone(), l.to_owned()));
        }
        Ok(key)
    }
}

fn yaml_str(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// The ` ```base ` YAML for one Dataview query, checked by parsing it as
/// a base.
pub fn convert_query(dql: &str) -> Result<String, Unsupported> {
    let mut out = Out::default();
    for (k, body) in commands(dql)? {
        match k.as_str() {
            "TABLE" | "LIST" => {
                out.kind = if k == "TABLE" { "table" } else { "list" };
                let mut body = body.as_str();
                let without_id = body.to_ascii_uppercase().starts_with("WITHOUT ID");
                if without_id {
                    body = body[10..].trim_start();
                }
                if !without_id {
                    out.order.push("file.name".into());
                }
                for col in split_commas(body) {
                    let (e, label) = split_as(&col);
                    let key = out.key(&e, label.as_deref())?;
                    if !out.order.contains(&key) {
                        out.order.push(key);
                    }
                }
            }
            "TASK" => return no("TASK queries list tasks, which .base views do not"),
            "CALENDAR" => return no("CALENDAR queries are not converted; use a calendar view"),
            "FLATTEN" => return no("FLATTEN has no .base equivalent"),
            "FROM" => out.filters.push(source(&body)?),
            "WHERE" => out.filters.push(emit(&parse_expr(&body)?)?),
            "SORT" => {
                for part in split_commas(&body) {
                    let mut words: Vec<&str> = part.split_whitespace().collect();
                    let dir = match words.last().map(|w| w.to_ascii_lowercase()) {
                        Some(w) if w == "desc" || w == "descending" => {
                            words.pop();
                            "DESC"
                        }
                        Some(w) if w == "asc" || w == "ascending" => {
                            words.pop();
                            "ASC"
                        }
                        _ => "ASC",
                    };
                    let key = out.key(&words.join(" "), None)?;
                    out.sort.push((key, dir));
                }
            }
            "GROUP BY" => {
                let (e, _) = split_as(&body);
                out.group = Some(out.key(&e, None)?);
            }
            "LIMIT" => {
                out.limit = Some(
                    body.trim()
                        .parse()
                        .map_err(|_| Unsupported(format!("LIMIT {body} is not a number")))?,
                );
            }
            _ => {}
        }
    }

    let mut y = String::new();
    match out.filters.len() {
        0 => {}
        1 => y.push_str(&format!("filters: {}\n", yaml_str(&out.filters[0]))),
        _ => {
            y.push_str("filters:\n  and:\n");
            for f in &out.filters {
                y.push_str(&format!("    - {}\n", yaml_str(f)));
            }
        }
    }
    if !out.formulas.is_empty() {
        y.push_str("formulas:\n");
        for (name, text) in &out.formulas {
            y.push_str(&format!("  {name}: {}\n", yaml_str(text)));
        }
    }
    if !out.display.is_empty() {
        y.push_str("properties:\n");
        for (key, name) in &out.display {
            y.push_str(&format!("  {key}:\n    displayName: {}\n", yaml_str(name)));
        }
    }
    y.push_str(&format!(
        "views:\n  - type: {}\n    name: Dataview\n",
        out.kind
    ));
    if !out.order.is_empty() {
        y.push_str("    order:\n");
        for k in &out.order {
            y.push_str(&format!("      - {k}\n"));
        }
    }
    if !out.sort.is_empty() {
        y.push_str("    sort:\n");
        for (k, d) in &out.sort {
            y.push_str(&format!("      - property: {k}\n        direction: {d}\n"));
        }
    }
    if let Some(g) = &out.group {
        y.push_str(&format!(
            "    groupBy:\n      property: {g}\n      direction: ASC\n"
        ));
    }
    if let Some(n) = out.limit {
        y.push_str(&format!("    limit: {n}\n"));
    }
    parse_base(&y).map_err(|e| Unsupported(format!("the converted view does not run: {e}")))?;
    Ok(y)
}

// ------------------------------------------------------------ planning

/// A block left as it was, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataviewSkip {
    /// The note.
    pub path: String,
    /// Line of the block's opening fence, from 1.
    pub line: usize,
    /// Why it was not converted.
    pub reason: String,
}

/// What `monk import dataview` would change.
#[derive(Debug, Default)]
pub struct DataviewPlan {
    /// One patch per note with a converted block.
    pub patches: Vec<Patch>,
    /// Blocks converted.
    pub converted: usize,
    /// Blocks left as they were.
    pub skipped: Vec<DataviewSkip>,
}

struct Span {
    /// Line indexes of the opening and closing fences.
    open: usize,
    close: Option<usize>,
    lang: String,
    body: String,
}

/// Fenced blocks whose info string starts with `dataview` (also
/// `dataviewjs`), by line.
fn spans(lines: &[&str]) -> Vec<Span> {
    let mut out = Vec::new();
    let mut open: Option<(String, Span)> = None;
    for (i, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        let first = trimmed.chars().next().filter(|c| *c == '`' || *c == '~');
        let fence: String = first
            .map(|f| trimmed.chars().take_while(|&c| c == f).collect())
            .unwrap_or_default();
        let is_fence = fence.len() >= 3 && indent <= 3;
        match &mut open {
            None if is_fence => {
                let lang = trimmed[fence.len()..]
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_owned();
                open = Some((
                    fence,
                    Span {
                        open: i,
                        close: None,
                        lang,
                        body: String::new(),
                    },
                ));
            }
            None => {}
            Some((f, span)) => {
                if is_fence
                    && fence.starts_with(f.as_str())
                    && trimmed[fence.len()..].trim().is_empty()
                {
                    span.close = Some(i);
                    let (_, span) = open.take().expect("open");
                    if span.lang.starts_with("dataview") {
                        out.push(span);
                    }
                } else {
                    span.body.push_str(line.trim_end_matches('\r'));
                    span.body.push('\n');
                }
            }
        }
    }
    if let Some((_, span)) = open
        && span.lang.starts_with("dataview")
    {
        out.push(span);
    }
    out
}

/// A note's text with its convertible ` ```dataview ` blocks rewritten,
/// how many were converted, and the rest with why. With `keep`, the old
/// block stays beside the new one inside a `%% … %%` comment.
pub fn convert_text(text: &str, keep: bool) -> (String, usize, Vec<(usize, String)>) {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let bare: Vec<&str> = lines
        .iter()
        .map(|l| l.trim_end_matches(['\n', '\r']))
        .collect();
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = String::with_capacity(text.len());
    let mut skipped = Vec::new();
    let mut converted = 0;
    let mut at = 0;
    for span in spans(&bare) {
        let reason = match (span.lang.as_str(), span.close) {
            ("dataviewjs", _) => Some("dataviewjs runs JavaScript, which Monk never runs".into()),
            (_, None) => Some("the block is not closed".into()),
            ("dataview", Some(_)) => None,
            (other, _) => Some(format!("`{other}` blocks are not converted")),
        };
        let yaml = match reason {
            Some(r) => Err(Unsupported(r)),
            None => convert_query(&span.body),
        };
        match yaml {
            Err(e) => skipped.push((span.open + 1, e.0)),
            Ok(yaml) => {
                let close = span.close.unwrap_or(span.open);
                out.extend(lines[at..span.open].iter().copied());
                if keep {
                    out.push_str(&format!("%%{nl}"));
                    out.extend(lines[span.open..=close].iter().copied());
                    if !lines[close].ends_with('\n') {
                        out.push_str(nl);
                    }
                    out.push_str(&format!("%%{nl}"));
                }
                out.push_str(&format!("```base{nl}"));
                out.push_str(&yaml.replace('\n', nl));
                out.push_str("```");
                if lines[close].ends_with('\n') {
                    out.push_str(nl);
                }
                at = close + 1;
                converted += 1;
            }
        }
    }
    out.extend(lines[at..].iter().copied());
    (out, converted, skipped)
}

impl Vault {
    /// Plan rewriting the ` ```dataview ` blocks of `notes` (those under
    /// `folder`, when given) as ` ```base ` blocks. Nothing is written:
    /// apply each patch with [`Vault::apply_patch`].
    pub fn plan_dataview(
        &self,
        notes: &[Note],
        folder: Option<&str>,
        keep: bool,
    ) -> Result<DataviewPlan, EditError> {
        let folder = folder.map(|f| format!("{}/", f.trim_matches('/')));
        let mut plan = DataviewPlan::default();
        for note in notes {
            if folder
                .as_ref()
                .is_some_and(|f| !note.path.starts_with(f.as_str()))
            {
                continue;
            }
            if !note.body.contains("```dataview") && !note.body.contains("~~~dataview") {
                continue;
            }
            let path = self.note_path(&note.path)?;
            let text = fs::read_to_string(&path).map_err(|source| EditError::Io {
                path: path.clone(),
                source,
            })?;
            let (new_text, converted, skipped) = convert_text(&text, keep);
            // Lines count in the whole file, frontmatter included.
            plan.skipped
                .extend(skipped.into_iter().map(|(line, reason)| DataviewSkip {
                    path: note.path.clone(),
                    line,
                    reason,
                }));
            if converted > 0 {
                plan.converted += converted;
                plan.patches.push(Patch::new(&note.path, &text, new_text));
            }
        }
        Ok(plan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conv(dql: &str) -> String {
        convert_query(dql).unwrap_or_else(|e| panic!("{dql}: {e}"))
    }

    #[test]
    fn a_table_from_a_tag_with_where_sort_and_limit() {
        let y = conv(
            "TABLE author AS \"Author\", rating, file.mtime\nFROM #book\nWHERE rating >= 4 AND status != \"dropped\"\nSORT rating DESC, file.name\nLIMIT 10",
        );
        assert!(y.contains("    - 'file.hasTag(\"book\")'"), "{y}");
        assert!(
            y.contains("    - 'rating >= 4 && status != \"dropped\"'"),
            "{y}"
        );
        assert!(
            y.contains("  note.author:\n    displayName: 'Author'"),
            "{y}"
        );
        assert!(y.contains("    order:\n      - file.name\n      - note.author\n      - note.rating\n      - file.mtime\n"), "{y}");
        assert!(
            y.contains("      - property: note.rating\n        direction: DESC"),
            "{y}"
        );
        assert!(
            y.contains("      - property: file.basename\n        direction: ASC"),
            "{y}"
        );
        assert!(y.contains("    limit: 10"), "{y}");
    }

    #[test]
    fn lists_folders_links_and_without_id() {
        let y = conv("LIST WITHOUT ID status FROM \"Projects\" and -#archived");
        assert!(y.contains("type: list"));
        assert!(!y.contains("- file.name"), "WITHOUT ID: {y}");
        assert!(
            y.contains("((file.inFolder(\"Projects\") || file.path == \"Projects.md\") && !file.hasTag(\"archived\"))"),
            "{y}"
        );
        let y = conv("LIST FROM [[Monk|the app]] or [[]]");
        assert!(
            y.contains("(file.hasLink(\"Monk\") || file.hasLink(this.file.basename))"),
            "{y}"
        );
    }

    #[test]
    fn functions_dates_and_formulas() {
        let y = conv(
            "TABLE length(file.outlinks) AS \"Links\", default(rating, 0)\nWHERE contains(file.tags, \"#paper\") and due <= date(today) + dur(7 days)\nGROUP BY status",
        );
        assert!(y.contains("col1: 'file.links.length'"), "{y}");
        assert!(y.contains("col2: 'if(rating, rating, 0)'"), "{y}");
        assert!(y.contains("formula.col1:\n    displayName: 'Links'"), "{y}");
        assert!(
            y.contains("formula.col2:\n    displayName: 'default(rating, 0)'"),
            "{y}"
        );
        assert!(
            y.contains("file.tags.contains(\"#paper\") && due <= today() + \"7 days\""),
            "{y}"
        );
        assert!(y.contains("groupBy:\n      property: note.status"), "{y}");
        // Names Bases cannot write bare, and `this`.
        let y = conv("TABLE due-date WHERE project = this.file.name");
        assert!(
            y.contains("note[\"due-date\"]") || y.contains("note.due-date"),
            "{y}"
        );
        assert!(y.contains("project == this.file.basename"), "{y}");
    }

    #[test]
    fn what_has_no_base_equivalent_is_refused() {
        for (q, why) in [
            ("TASK FROM #todo", "TASK"),
            ("CALENDAR due", "CALENDAR"),
            ("TABLE x FLATTEN tags", "FLATTEN"),
            ("TABLE rows.file.link GROUP BY status", "rows"),
            ("LIST FROM outgoing([[A]])", "outgoing"),
            ("TABLE regexmatch(\"a\", x)", "regexmatch"),
            ("LIST WHERE file.inlinks", "file.inlinks"),
            ("WHERE x = 1", "starts with"),
            ("TABLE x WHERE date(sow) < due", "sow"),
        ] {
            let e = convert_query(q).expect_err(q);
            assert!(e.0.contains(why), "{q}: {e}");
        }
    }

    #[test]
    fn notes_are_rewritten_block_by_block() {
        let text = "---\ntitle: x\n---\n# Reading\n\n```dataview\nTABLE rating FROM #book\n```\n\nmiddle\n\n```dataviewjs\ndv.list([1])\n```\n\n```dataview\nTASK FROM #todo\n```\nend\n";
        let (new, n, skipped) = convert_text(text, false);
        assert_eq!(n, 1);
        assert!(
            new.contains("```base\nfilters: 'file.hasTag(\"book\")'\n"),
            "{new}"
        );
        assert!(!new.contains("TABLE rating"), "{new}");
        assert!(new.contains("dv.list([1])"), "dataviewjs kept");
        assert!(new.contains("TASK FROM #todo"), "TASK kept");
        assert!(new.ends_with("end\n"));
        let lines: Vec<_> = skipped.iter().map(|(l, _)| *l).collect();
        assert_eq!(lines, [12, 16]);
        assert!(skipped[0].1.contains("JavaScript"));

        let (kept, ..) = convert_text(text, true);
        assert!(
            kept.contains("%%\n```dataview\nTABLE rating FROM #book\n```\n%%\n```base\n"),
            "{kept}"
        );

        // Windows line endings stay Windows line endings.
        let crlf = text.replace('\n', "\r\n");
        let (new, n, _) = convert_text(&crlf, false);
        assert_eq!(n, 1);
        assert!(!new.replace("\r\n", "").contains('\n'), "{new:?}");
    }
}
