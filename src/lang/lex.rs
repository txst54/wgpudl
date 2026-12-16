//! Tokeniser. Blocks come from indentation; newlines vanish inside brackets and after a trailing comma or operator.
use super::{Error, R};

#[derive(Debug, Clone, PartialEq)]
pub enum T {
    Num(f64),
    /// Raw text; `true` when `{}` interpolation applies.
    Str(String, bool),
    Color([f32; 4]),
    Id(String),
    Op(&'static str),
    Newline,
    Indent,
    Dedent,
    End,
}

const OPS: [&str; 41] = [
    "..=", "**=", ":=", "**", "==", "!=", "<=", ">=", "+=", "-=", "*=", "/=", "..", "->", "//", "+", "-", "*", "/",
    "%", "<", ">", "=", "(", ")", "[", "]", "{", "}", ",", ":", ";", ".", "?", "&", "|", "^", "~", "@", "!", "$",
];

pub fn lex(src: &str) -> R<Vec<(T, usize)>> {
    let b: Vec<char> = src.chars().collect();
    let (mut out, mut i, mut line, mut nest, mut indents): (Vec<(T, usize)>, _, _, _, _) =
        (vec![], 0, 1, 0i32, vec![0]);
    let mut bol = true;
    while i < b.len() {
        let c = b[i];
        if bol && nest == 0 {
            let st = i;
            while i < b.len() && matches!(b[i], ' ' | '\t') {
                i += 1
            }
            let blank = i >= b.len() || matches!(b[i], '\n' | '\r') || (b[i] == '/' && b.get(i + 1) == Some(&'/'));
            if !blank {
                let w = i - st;
                if w > *indents.last().unwrap() {
                    indents.push(w);
                    out.push((T::Indent, line))
                }
                while w < *indents.last().unwrap() {
                    indents.pop();
                    out.push((T::Dedent, line))
                }
                if w != *indents.last().unwrap() {
                    return Err(Error::new(line, "this line's indentation matches no enclosing block"));
                }
            }
            bol = false;
            continue;
        }
        bol = false;
        if c == '/' && b.get(i + 1) == Some(&'/') {
            while i < b.len() && b[i] != '\n' {
                i += 1
            }
            continue;
        }
        if c == '\n' {
            let cont = nest > 0
                || matches!(
                    out.last(),
                    Some((T::Op("," | "+" | "-" | "*" | "/" | "=" | ":=" | "->" | "**"), _))
                        | Some((T::Newline | T::Indent | T::Dedent, _))
                        | None
                );
            if !cont {
                out.push((T::Newline, line))
            }
            // a continued statement ignores the next line's indentation
            let joined = matches!(out.last(), Some((T::Op("," | "+" | "-" | "*" | "/" | "=" | ":=" | "->" | "**"), _)));
            line += 1;
            i += 1;
            bol = !joined;
            continue;
        }
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c.is_ascii_digit()
            || (c == '.' && b.get(i + 1).is_some_and(|d| d.is_ascii_digit()) && b.get(i.wrapping_sub(1)) != Some(&'.'))
        {
            let st = i;
            if c == '0' && b.get(i + 1) == Some(&'x') {
                i += 2;
                while i < b.len() && b[i].is_ascii_hexdigit() {
                    i += 1
                }
                let s: String = b[st + 2..i].iter().collect();
                out.push((
                    T::Num(u64::from_str_radix(&s, 16).map_err(|_| Error::new(line, "bad hex number"))? as f64),
                    line,
                ));
                continue;
            }
            while i < b.len()
                && (b[i].is_ascii_digit()
                    || (b[i] == '.' && b.get(i + 1) != Some(&'.') && !b.get(i + 1).is_some_and(|c| c.is_alphabetic())))
            {
                i += 1
            }
            if i < b.len()
                && matches!(b[i], 'e' | 'E')
                && b.get(i + 1).is_some_and(|d| d.is_ascii_digit() || *d == '-' || *d == '+')
            {
                i += 2;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1
                }
            }
            let s: String = b[st..i].iter().collect();
            out.push((T::Num(s.parse().map_err(|_| Error::new(line, format!("bad number {s}")))?), line));
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let st = i;
            while i < b.len() && (b[i].is_alphanumeric() || b[i] == '_') {
                i += 1
            }
            out.push((T::Id(b[st..i].iter().collect()), line));
            continue;
        }
        if c == '#' {
            let st = i + 1;
            i += 1;
            while i < b.len() && b[i].is_ascii_hexdigit() {
                i += 1
            }
            let mut h: Vec<char> = b[st..i].to_vec();
            if h.len() == 3 {
                h = h.iter().flat_map(|c| [*c, *c]).collect()
            }
            if h.len() == 6 {
                h.extend(['f', 'f'])
            }
            if h.len() != 8 {
                return Err(Error::new(line, "colours look like #rgb, #rrggbb or #rrggbbaa"));
            }
            let x = |k: usize| u8::from_str_radix(&h[k..k + 2].iter().collect::<String>(), 16).unwrap() as f32 / 255.0;
            out.push((T::Color([x(0), x(2), x(4), x(6)]), line));
            continue;
        }
        if c == '"' {
            let l0 = line;
            if b[i..].starts_with(&['"', '"', '"']) {
                let st = i + 3;
                i = st;
                while i < b.len() && !b[i..].starts_with(&['"', '"', '"']) {
                    if b[i] == '\n' {
                        line += 1
                    }
                    i += 1
                }
                if i >= b.len() {
                    return Err(Error::new(l0, "unterminated triple-quoted string"));
                }
                out.push((T::Str(b[st..i.min(b.len())].iter().collect(), false), l0));
                i += 3;
                continue;
            }
            let (mut s, mut depth) = (String::new(), 0);
            i += 1;
            while i < b.len() && (b[i] != '"' || depth > 0) {
                match b[i] {
                    '\n' => return Err(Error::new(l0, "unterminated string")),
                    '\\' if depth == 0 => {
                        i += 1;
                        s.push(match b.get(i) {
                            Some('n') => '\n',
                            Some('t') => '\t',
                            Some(c) => *c,
                            None => break,
                        })
                    }
                    c => {
                        if c == '{' {
                            depth += 1
                        }
                        if c == '}' {
                            depth -= 1
                        }
                        s.push(c)
                    }
                }
                i += 1;
            }
            if i >= b.len() {
                return Err(Error::new(l0, "unterminated string"));
            }
            i += 1;
            out.push((T::Str(s, true), l0));
            continue;
        }
        let Some(op) = OPS.iter().find(|o| o.chars().enumerate().all(|(k, ch)| b.get(i + k) == Some(&ch))) else {
            return Err(Error::new(line, format!("unexpected character '{c}'")));
        };
        match *op {
            "(" | "[" | "{" => nest += 1,
            ")" | "]" | "}" => nest -= 1,
            _ => {}
        }
        out.push((T::Op(op), line));
        i += op.len();
    }
    if !matches!(out.last(), Some((T::Newline, _)) | None) {
        out.push((T::Newline, line))
    }
    while indents.len() > 1 {
        indents.pop();
        out.push((T::Dedent, line))
    }
    out.push((T::End, line));
    Ok(out)
}
