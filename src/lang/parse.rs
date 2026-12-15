//! Recursive-descent parser that resolves names to slots as it goes.
use super::{
    ast::*,
    lex::{lex, T},
    Error, R,
};
use crate::value::V;
use std::collections::HashMap;
use std::rc::Rc;

/// Variables the runtime provides.
pub const VARS: [&str; 13] =
    ["fragCoord", "time", "dt", "now", "frame", "mouse", "width", "height", "key", "pi", "inf", "fps", "tau"];

struct Frame {
    local_types: HashMap<usize, Type>,
    scopes: Vec<Vec<(Name, usize)>>,
    slots: usize,
    captures: Vec<(usize, usize)>,
    class: Option<Rc<Vec<Name>>>,
    ctor: bool,
}

impl Frame {
    fn new(class: Option<Rc<Vec<Name>>>) -> Self {
        Frame { local_types: HashMap::new(), scopes: vec![vec![]], slots: 0, captures: vec![], class, ctor: false }
    }
    fn add(&mut self, n: &str) -> usize {
        let s = self.slots;
        self.slots += 1;
        self.scopes.last_mut().unwrap().push((n.into(), s));
        s
    }
    fn find(&self, n: &str) -> Option<usize> {
        self.scopes.iter().rev().find_map(|s| s.iter().rev().find(|x| &*x.0 == n).map(|x| x.1))
    }
}

type Params = (Vec<(Name, Option<E>)>, Vec<Option<Type>>);

pub struct Parser<'a> {
    sources: &'a super::modules::Sources,
    ns: String,
    t: Vec<(T, usize)>,
    i: usize,
    frames: Vec<Frame>,
    globals: HashMap<String, (usize, bool)>, // slot, derived?
    builtin: &'a dyn Fn(&str) -> Option<V>,
    prog: Program,
    frame_body: Vec<St>,
    declarations: HashMap<String, usize>,
    ends: HashMap<usize, usize>,
}

pub fn parse(src: &str, builtin: &dyn Fn(&str) -> Option<V>) -> R<Program> {
    tokens(lex(src)?, builtin, &Default::default())
}
pub(super) fn tokens(
    t: Vec<(T, usize)>,
    builtin: &dyn Fn(&str) -> Option<V>,
    sources: &super::modules::Sources,
) -> R<Program> {
    let mut p = Parser {
        sources,
        ns: String::new(),
        t,
        i: 0,
        frames: vec![Frame::new(None)],
        globals: HashMap::new(),
        builtin,
        prog: Program::default(),
        frame_body: vec![],
        declarations: HashMap::new(),
        ends: HashMap::new(),
    };
    p.prescan()?;
    for name in p.declarations.keys().cloned().collect::<Vec<_>>() {
        p.resolve_type(&name)?;
    }
    p.i = 0;
    let mut body = vec![];
    while *p.peek() != T::End {
        p.ns = sources.scope(p.line()).into();
        p.top(&mut body)?
    }
    let slots = p.frames[0].slots;
    let def = |name: &str, body| {
        Rc::new(FnDef {
            name: name.into(),
            local_types: p.frames[0].local_types.clone(),
            params: vec![],
            param_types: vec![],
            return_type: None,
            slots,
            captures: vec![],
            body,
            memo: false,
        })
    };
    p.prog.main = Some(def("main", body));
    if !p.frame_body.is_empty() {
        let b = std::mem::take(&mut p.frame_body);
        p.prog.frame = Some(def("frame", b))
    }
    Ok(p.prog)
}

impl Parser<'_> {
    fn peek(&self) -> &T {
        &self.t[self.i].0
    }
    fn at(&self, k: usize) -> &T {
        &self.t[(self.i + k).min(self.t.len() - 1)].0
    }
    fn line(&self) -> usize {
        self.t[self.i].1
    }
    fn next(&mut self) -> T {
        let t = self.t[self.i].0.clone();
        if self.i + 1 < self.t.len() {
            self.i += 1
        }
        t
    }
    fn op(&mut self, o: &str) -> bool {
        if matches!(self.peek(), T::Op(x) if *x == o) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn is_op(&self, o: &str) -> bool {
        matches!(self.peek(), T::Op(x) if *x == o)
    }
    fn word(&mut self, w: &str) -> bool {
        if self.is_word(w) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn is_word(&self, w: &str) -> bool {
        matches!(self.peek(), T::Id(x) if x == w)
    }
    fn err<X>(&self, m: impl Into<String>) -> R<X> {
        Err(Error::new(self.line(), m))
    }
    fn show(&self) -> String {
        match self.peek() {
            T::Id(s) => format!("`{s}`"),
            T::Op(s) => format!("`{s}`"),
            T::Num(n) => format!("{n}"),
            T::Str(s, _) => format!("\"{s}\""),
            T::Color(_) => "a colour".into(),
            T::Newline | T::End => "end of line".into(),
            T::Indent => "an indented block".into(),
            T::Dedent => "end of block".into(),
        }
    }
    fn want(&mut self, o: &str) -> R<()> {
        if self.op(o) {
            Ok(())
        } else {
            let s = self.show();
            self.err(format!("expected `{o}`, found {s}"))
        }
    }
    fn ident(&mut self) -> R<Name> {
        match self.next() {
            T::Id(s) => Ok(s.into()),
            _ => {
                self.i -= 1;
                let s = self.show();
                self.err(format!("expected a name, found {s}"))
            }
        }
    }

    /// Register every top-level name first, so functions can mention globals declared further down.
    fn prescan(&mut self) -> R<()> {
        let (mut depth, mut nest, mut bol) = (0, 0, true);
        for k in 0..self.t.len() {
            match &self.t[k].0 {
                T::Indent => {
                    depth += 1;
                    continue;
                }
                T::Dedent => {
                    depth -= 1;
                    continue;
                }
                T::Newline => {
                    bol = true;
                    continue;
                }
                T::Op("(" | "[" | "{") => nest += 1,
                T::Op(")" | "]" | "}") => nest -= 1,
                T::Op(";") if nest == 0 => {
                    bol = true;
                    continue;
                }
                T::Id(w) if depth == 0 && bol => {
                    self.ns = self.sources.scope(self.t[k].1).into();
                    let name = |j: usize| match self.t.get(j) {
                        Some((T::Id(n), _)) => Some(n.clone()),
                        _ => None,
                    };
                    if matches!(w.as_str(), "type" | "struct" | "class") {
                        if let Some(n) = name(k + 1) {
                            let full = format!("{}{n}", self.ns);
                            if Type::builtin(&n) || self.declarations.insert(full, k).is_some() {
                                return Err(Error::new(self.t[k].1, format!("duplicate type `{n}`")));
                            }
                        }
                    }
                    match w.as_str() {
                        "fn" | "class" | "struct" | "param" => {
                            if let Some(n) = name(k + 1) {
                                self.global(&n, false);
                            }
                        }
                        "memo" => {
                            if let Some(n) = name(k + 2) {
                                self.global(&n, false);
                            }
                        }
                        "let" => {
                            let (mut j, mut d, mut head) = (k + 1, 0, true);
                            while !matches!(self.t[j].0, T::Newline | T::End)
                                && !(d == 0 && matches!(self.t[j].0, T::Op(";")))
                            {
                                match &self.t[j].0 {
                                    T::Op("(" | "[" | "{") => d += 1,
                                    T::Op(")" | "]" | "}") => d -= 1,
                                    T::Op(",") if d == 0 => {
                                        head = true;
                                        j += 1;
                                        continue;
                                    }
                                    // `, name` inside a value (lambda bodies, conditionals) is not a declaration
                                    T::Id(n)
                                        if d == 0
                                            && head
                                            && matches!(self.t[j + 1].0, T::Op("=" | "," | ":") | T::Newline) =>
                                    {
                                        let n = n.clone();
                                        self.global(&n, false);
                                    }
                                    _ => {}
                                }
                                head = false;
                                j += 1;
                            }
                        }
                        n if matches!(self.t.get(k + 1), Some((T::Op(":="), _)))
                            || (matches!(self.t.get(k + 1), Some((T::Op(":"), _)))
                                && self.t[k + 2..]
                                    .iter()
                                    .take_while(|(t, _)| !matches!(t, T::Newline | T::End | T::Op(";")))
                                    .any(|(t, _)| *t == T::Op(":="))) =>
                        {
                            let n = n.to_string();
                            self.global(&n, true);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
            bol = false;
        }
        Ok(())
    }

    fn annotation(&mut self) -> R<Type> {
        let mut n = self.ident()?.to_string();
        while self.op(".") {
            n.push('.');
            n.push_str(&self.ident()?);
        }
        let mut ty =
            if Type::builtin(&n) { Type::Named(n.into()) } else { self.resolve_type(&format!("{}{n}", self.ns))? };
        while self.op("[") {
            let size = if self.op("]") {
                None
            } else {
                let T::Num(n) = self.next() else { return self.err("expected an array length") };
                if n.fract() != 0. || !(1.0..=4294967295.).contains(&n) {
                    return self.err("expected a positive integer array length");
                }
                self.want("]")?;
                Some(n as usize)
            };
            ty = Type::Array(Box::new(ty), size);
        }
        Ok(ty)
    }

    // Resolve forward references on demand, restoring the caller's token cursor and namespace.
    fn resolve_type(&mut self, full: &str) -> R<Type> {
        if let Some(t) = self.prog.types.get(full) {
            return Ok(t.clone());
        }
        let Some(index) = self.declarations.get_mut(full) else { return self.err(format!("unknown type `{full}`")) };
        let start = std::mem::replace(index, usize::MAX);
        if start == usize::MAX {
            return self.err(format!("recursive type `{full}`"));
        }
        let saved = self.i;
        self.i = start;
        let ns = std::mem::replace(&mut self.ns, self.sources.scope(self.t[start].1).into());
        let ty = if self.word("type") {
            self.ident()?;
            self.want("=")?;
            let t = self.annotation()?;
            self.end()?;
            t
        } else if self.word("struct") {
            self.ident()?;
            self.op(":");
            if !matches!((self.peek(), self.at(1)), (T::Newline, T::Indent)) {
                return self.err("expected indented struct fields");
            }
            self.i += 2;
            let mut fields = vec![];
            while *self.peek() != T::Dedent {
                let field = self.ident()?;
                if fields.iter().any(|(n, _)| n == &field) {
                    return self.err(format!("duplicate field `{field}`"));
                }
                self.want(":")?;
                fields.push((field, self.annotation()?));
                if !self.op(",") {
                    self.end()?
                }
            }
            self.i += 1;
            Type::Record(full.into(), fields)
        } else {
            Type::Named(full.into())
        };
        self.ends.insert(start, self.i);
        self.prog.types.insert(full.into(), ty.clone());
        self.i = saved;
        self.ns = ns;
        Ok(ty)
    }
    fn global(&mut self, n: &str, derived: bool) -> usize {
        let name = format!("{}{n}", self.ns);
        let n = name.as_str();
        let k = self.globals.len();
        let g = *self.globals.entry(n.into()).or_insert_with(|| {
            self.prog.globals.push(n.into());
            (k, derived)
        });
        g.0
    }

    // ------------------------------------------------------------ top level

    fn top(&mut self, body: &mut Vec<St>) -> R<()> {
        let line = self.line();
        if (self.is_word("type") || self.is_word("struct")) && self.ends.contains_key(&self.i) {
            let end = self.ends[&self.i];
            if self.word("struct") {
                let name = self.ident()?;
                let g = self.global(&name, false);
                let ty = self.prog.types[&format!("{}{name}", self.ns)].clone();
                let Type::Record(_, fields) = &ty else { unreachable!() };
                let map =
                    E::Map(fields.iter().enumerate().map(|(i, (n, _))| (E::Lit(V::str(n)), E::Local(i))).collect());
                let f = FnDef {
                    name,
                    params: fields.iter().map(|(n, _)| (n.clone(), None)).collect(),
                    param_types: fields.iter().map(|(_, t)| Some(t.clone())).collect(),
                    local_types: Default::default(),
                    slots: fields.len(),
                    return_type: Some(ty),
                    captures: vec![],
                    body: vec![St { line, s: S::Return(Some(map)) }],
                    memo: false,
                };
                self.prog.fns.push((g, Rc::new(f)));
            }
            self.i = end;
            return Ok(());
        }
        if self.word("fn") || (self.is_word("memo") && matches!(self.at(1), T::Id(w) if w == "fn")) {
            let memo = self.word("memo");
            if memo {
                self.i += 1
            }
            let name = self.ident()?;
            let f = self.function(name.clone(), memo)?;
            let g = self.global(&name, false);
            self.prog.fns.push((g, f));
            return Ok(());
        }
        if self.word("class") {
            return self.class();
        }
        if self.is_word("on") && matches!(self.at(1), T::Id(_)) {
            self.i += 1;
            let event = self.ident()?;
            let mut filter = vec![];
            while !self.is_op(":") && !matches!(self.peek(), T::Newline) {
                match self.next() {
                    T::Str(s, _) | T::Id(s) => filter.push(V::str(&s)),
                    T::Num(n) => filter.push(V::str(&n.to_string())),
                    _ => return Err(Error::new(line, "event filters are names or strings, like `on key \"W\", up:`")),
                }
                self.op(",");
            }
            if &*event == "change" && !self.ns.is_empty() {
                for item in &mut filter {
                    if let V::Str(name) = item {
                        *name = format!("{}{name}", self.ns).into();
                    }
                }
            }
            let body = self.function_body(event.clone(), Params::default(), false, None)?;
            self.prog.handlers.push(Handler { event, filter, body });
            return Ok(());
        }
        if self.word("every") {
            let t = self.expr()?;
            let body = self.function_body("every".into(), Params::default(), false, None)?;
            let E::Lit(v) = t else { return Err(Error::new(line, "`every` takes a constant number of seconds")) };
            self.prog.handlers.push(Handler { event: "every".into(), filter: vec![v], body });
            return Ok(());
        }
        if self.word("param") {
            return self.param(line);
        }
        if ["draw", "dispatch", "run"].iter().any(|w| self.is_word(w)) && !matches!(self.at(1), T::Op("(" | "=" | "."))
        {
            let s = self.stmt_line()?;
            self.frame_body.extend(s);
            return Ok(());
        }
        let s = self.stmt()?;
        // a loop or condition around draws runs every frame, like the draws themselves
        if s.iter().any(|s| draws(&s.s)) {
            self.frame_body.extend(s)
        } else {
            body.extend(s)
        }
        Ok(())
    }

    fn param(&mut self, line: usize) -> R<()> {
        let name = self.ident()?;
        let ty = if self.op(":") { Some(self.annotation()?) } else { None };
        self.want("=")?;
        let mut init = self.sum()?;
        let (mut range, mut options) = (None, None);
        if self.word("in") {
            match self.expr()? {
                E::Range(a, b, _) => range = Some((*a, *b)),
                e => options = Some(e),
            }
        }
        let label = if let T::Str(s, _) = self.peek().clone() {
            self.i += 1;
            s
        } else {
            name.replace('_', " ")
        };
        self.end()?;
        let global = self.global(&name, false);
        if let Some(t) = ty {
            self.prog.global_types.insert(global, t.clone());
            init = E::Typed(Box::new(init), t);
        }
        self.prog.params.push(Param { global, label, init, range, options, line });
        Ok(())
    }

    fn class(&mut self) -> R<()> {
        let name = self.ident()?;
        let g = self.global(&name, false);
        let (params, param_types) = if self.is_op("(") { self.params()? } else { Params::default() };
        self.op(":");
        // fields = parameters + every `let` in the class body
        let mut fields: Vec<Name> = params.iter().map(|p| p.0.clone()).collect();
        if matches!((self.peek(), self.at(1)), (T::Newline, T::Indent)) {
            let (mut k, mut depth) = (self.i + 2, 1);
            let mut bol = true;
            while depth > 0 {
                match &self.t[k].0 {
                    T::Indent => depth += 1,
                    T::Dedent => depth -= 1,
                    T::Newline | T::Op(";") => {
                        bol = true;
                        k += 1;
                        continue;
                    }
                    T::Id(w) if w == "let" && depth == 1 && bol => {
                        let (mut j, mut d, mut head) = (k + 1, 0, true);
                        while !matches!(self.t[j].0, T::Newline | T::End) {
                            match &self.t[j].0 {
                                T::Op("(" | "[" | "{") => d += 1,
                                T::Op(")" | "]" | "}") => d -= 1,
                                T::Op(",") if d == 0 => {
                                    head = true;
                                    j += 1;
                                    continue;
                                }
                                T::Id(n) if head && matches!(self.t[j + 1].0, T::Op("=" | "," | ":") | T::Newline) => {
                                    fields.push(n.as_str().into())
                                }
                                _ => {}
                            }
                            head = false;
                            j += 1;
                        }
                    }
                    _ => {}
                }
                bol = false;
                k += 1;
            }
        }
        let fields = Rc::new(fields);
        self.frames.push(Frame { ctor: true, ..Frame::new(Some(fields.clone())) });
        for p in &params {
            self.frames.last_mut().unwrap().add(&p.0);
        }
        self.frames.last_mut().unwrap().scopes.push(vec![]);
        let mut body: Vec<St> = params
            .iter()
            .enumerate()
            .map(|(k, _)| St { line: self.line(), s: S::Assign(E::Field(k), None, E::Local(k)) })
            .collect();
        // constructor code sees fields, not parameter copies
        self.frames.last_mut().unwrap().scopes[0].clear();
        let mut methods = vec![];
        if matches!(self.peek(), T::Newline) && matches!(self.at(1), T::Indent) {
            self.i += 2;
            while !matches!(self.peek(), T::Dedent) {
                if self.word("fn") {
                    let n = self.ident()?;
                    let ps = if self.is_op("(") { self.params()? } else { Params::default() };
                    methods.push(self.function_body(n, ps, false, Some(fields.clone()))?);
                } else {
                    let s = self.stmt()?;
                    body.extend(s)
                }
            }
            self.i += 1;
        } else {
            self.end()?
        }
        let f = self.frames.pop().unwrap();
        let mut field_types = param_types.clone();
        field_types.resize(fields.len(), None);
        for stmt in &body {
            if let S::Assign(E::Field(k), None, E::Typed(_, ty)) = &stmt.s {
                field_types[*k] = Some(ty.clone());
            }
        }
        let init = Rc::new(FnDef {
            name: name.clone(),
            params,
            param_types,
            return_type: None,
            local_types: f.local_types,
            slots: f.slots,
            captures: vec![],
            body,
            memo: false,
        });
        let class = Class {
            name: self.prog.globals[g].clone(),
            fields: fields.to_vec(),
            field_types,
            init,
            methods: Default::default(),
        };
        class.methods.set(methods).ok();
        self.prog.classes.push((g, Rc::new(class)));
        Ok(())
    }

    // ------------------------------------------------------------ functions

    fn params(&mut self) -> R<Params> {
        self.want("(")?;
        let mut v = vec![];
        let mut types = vec![];
        while !self.op(")") {
            let n = self.ident()?;
            if v.iter().any(|(key, _)| key == &n) {
                return self.err(format!("duplicate parameter `{n}`"));
            }
            types.push(if self.op(":") { Some(self.annotation()?) } else { None });
            let d = if self.op("=") { Some(self.expr()?) } else { None };
            v.push((n, d));
            if !self.op(",") && !self.is_op(")") {
                let s = self.show();
                return self.err(format!("expected `,` or `)`, found {s}"));
            }
        }
        Ok((v, types))
    }

    fn function(&mut self, name: Name, memo: bool) -> R<Rc<FnDef>> {
        let ps = if self.is_op("(") { self.params()? } else { Params::default() };
        self.function_body(name, ps, memo, None)
    }

    /// `= expr`, `: statements` or an indented block.
    fn function_body(
        &mut self,
        name: Name,
        (params, param_types): Params,
        memo: bool,
        class: Option<Rc<Vec<Name>>>,
    ) -> R<Rc<FnDef>> {
        let return_type = if self.op("->") { Some(self.annotation()?) } else { None };
        let mut f = Frame::new(class);
        for p in &params {
            f.add(&p.0);
        }
        self.frames.push(f);
        let line = self.line();
        let body = if self.op("=") {
            let e = self.expr()?;
            self.end()?;
            vec![St { line, s: S::Return(Some(e)) }]
        } else {
            self.block()?
        };
        let f = self.frames.pop().unwrap();
        Ok(Rc::new(FnDef {
            name,
            params,
            local_types: f.local_types,
            param_types,
            return_type,
            slots: f.slots,
            captures: f.captures,
            body,
            memo,
        }))
    }

    fn lambda(&mut self, params: Vec<Name>) -> R<E> {
        let class = self.frames.last().unwrap().class.clone();
        let mut f = Frame::new(class);
        for p in &params {
            f.add(p);
        }
        self.frames.push(f);
        let line = self.line();
        let e = self.expr()?;
        let f = self.frames.pop().unwrap();
        Ok(E::Lambda(Rc::new(FnDef {
            name: "lambda".into(),
            param_types: vec![],
            return_type: None,
            params: params.into_iter().map(|p| (p, None)).collect(),
            local_types: f.local_types,
            slots: f.slots,
            captures: f.captures,
            body: vec![St { line, s: S::Return(Some(e)) }],
            memo: false,
        })))
    }

    fn resolve(&mut self, n: &str) -> R<E> {
        fn capture(frames: &mut [Frame], n: &str) -> Option<usize> {
            let (last, outer) = frames.split_last_mut()?;
            if let Some(s) = last.find(n) {
                return Some(s);
            }
            let s = capture(outer, n)?;
            let mine = last.slots;
            last.slots += 1;
            last.scopes[0].push((n.into(), mine));
            last.captures.push((s, mine));
            Some(mine)
        }
        // `main`'s locals are not capturable by functions, only by lambdas written in it
        if let Some(s) = capture(&mut self.frames, n) {
            return Ok(E::Local(s));
        }
        if let Some(c) = &self.frames.last().unwrap().class {
            if let Some(k) = c.iter().position(|f| &**f == n) {
                return Ok(E::Field(k));
            }
        }
        if n == "self" {
            return Ok(E::This);
        }
        let mut full = format!("{}{n}", self.ns);
        while self.sources.aliases.contains(&format!("{full}.")) && self.op(".") {
            full.push('.');
            full.push_str(&self.ident()?);
        }
        if let Some(path) = self.sources.shaders.get(&full) {
            return Ok(E::Lit(V::str(path)));
        }
        if let Some((g, d)) = self.globals.get(&full) {
            return Ok(if *d { E::Derived(*g) } else { E::Global(*g) });
        }
        if VARS.contains(&n) {
            return Ok(E::Var(n.into()));
        }
        if let Some(v) = (self.builtin)(n) {
            return Ok(E::Lit(v));
        }
        self.i -= 1;
        let near = self
            .globals
            .keys()
            .filter(|k| {
                k.eq_ignore_ascii_case(n)
                    || (k.len() > 2 && n.len() > 2 && (k.starts_with(n) || n.starts_with(k.as_str())))
            })
            .min()
            .map(|k| format!(" (did you mean `{k}`?)"))
            .unwrap_or_default();
        self.err(format!("`{n}` is not defined{near}"))
    }

    // ------------------------------------------------------------ statements

    fn end(&mut self) -> R<()> {
        match self.peek() {
            T::Newline => {
                self.i += 1;
                Ok(())
            }
            T::End | T::Dedent => Ok(()),
            T::Op(";") => {
                self.i += 1;
                Ok(())
            }
            T::Id(w) if w == "else" => Ok(()),
            _ => {
                let s = self.show();
                self.err(format!("unexpected {s}"))
            }
        }
    }

    fn block(&mut self) -> R<Vec<St>> {
        self.op(":");
        self.frames.last_mut().unwrap().scopes.push(vec![]);
        let mut v = vec![];
        if matches!(self.peek(), T::Newline) {
            self.i += 1;
            if !matches!(self.peek(), T::Indent) {
                return self.err("expected an indented block");
            }
            self.i += 1;
            while !matches!(self.peek(), T::Dedent | T::End) {
                v.extend(self.stmt()?)
            }
            if matches!(self.peek(), T::Dedent) {
                self.i += 1
            }
        } else {
            loop {
                // `a; b; c` on one line
                let l0 = self.i;
                v.extend(self.stmt()?);
                if !matches!(self.t[self.i - 1].0, T::Op(";")) || self.i == l0 {
                    break;
                }
            }
        }
        self.frames.last_mut().unwrap().scopes.pop();
        Ok(v)
    }

    fn stmt_line(&mut self) -> R<Vec<St>> {
        self.stmt()
    }

    fn stmt(&mut self) -> R<Vec<St>> {
        let line = self.line();
        let one = |s| Ok(vec![St { line, s }]);
        let word = match self.peek() {
            T::Id(w) => w.clone(),
            _ => String::new(),
        };
        // keywords only count when not used as an ordinary name (`draw = 3`, `draw.x`)
        let kw = !matches!(self.at(1), T::Op("=" | "." | "+=" | "-=" | "*=" | "/=" | ":="));
        match word.as_str() {
            "let" => {
                self.i += 1;
                return self.lets(line);
            }
            "if" if kw => {
                // `else` on its own line belongs to the `if` that starts a line, not to one nested after a colon
                let nested = self.i > 0 && !matches!(self.t[self.i - 1].0, T::Newline | T::Indent | T::Dedent);
                self.i += 1;
                let mut arms = vec![];
                let c = self.expr()?;
                arms.push((c, self.block()?));
                let mut other = vec![];
                loop {
                    if nested && matches!(self.t[self.i - 1].0, T::Newline) {
                        break;
                    }
                    if self.word("elif") {
                        let c = self.expr()?;
                        arms.push((c, self.block()?))
                    } else if self.word("else") {
                        if self.word("if") {
                            let c = self.expr()?;
                            arms.push((c, self.block()?));
                            continue;
                        }
                        other = self.block()?;
                        break;
                    } else {
                        break;
                    }
                }
                return one(S::If(arms, other));
            }
            "for" if kw => {
                self.i += 1;
                self.frames.last_mut().unwrap().scopes.push(vec![]);
                let names = self.names()?;
                if !self.word("in") {
                    return self.err("expected `in`");
                }
                let it = self.expr()?;
                let slots = names.iter().map(|n| self.frames.last_mut().unwrap().add(n)).collect();
                let body = self.block()?;
                self.frames.last_mut().unwrap().scopes.pop();
                return one(S::For(slots, it, body));
            }
            "gpu" if matches!(self.at(1), T::Id(w) if w == "for") => {
                self.i += 1;
                let Some(St { s: S::For(vars, over, body), .. }) = self.stmt()?.pop() else { unreachable!() };
                return one(S::Gpu(Rc::new(GpuLoop { vars, over, body, line })));
            }
            "while" if kw => {
                self.i += 1;
                let c = self.expr()?;
                return one(S::While(c, self.block()?));
            }
            "return" if kw => {
                self.i += 1;
                let e = if matches!(self.peek(), T::Newline | T::Op(";") | T::Dedent | T::End) {
                    None
                } else {
                    Some(self.expr()?)
                };
                self.end()?;
                return one(S::Return(e));
            }
            "break" if kw => {
                self.i += 1;
                self.end()?;
                return one(S::Break);
            }
            "continue" if kw => {
                self.i += 1;
                self.end()?;
                return one(S::Continue);
            }
            "draw" if kw && !matches!(self.at(1), T::Op("(")) => {
                let d = self.draw(true)?;
                return one(S::Draw(d));
            }
            "dispatch" if kw && !matches!(self.at(1), T::Op("(")) => {
                let d = self.draw(false)?;
                return one(S::Dispatch(d));
            }
            "run" if kw && !matches!(self.at(1), T::Op("(")) => {
                let d = self.draw(false)?;
                return one(S::Run(d));
            }
            _ => {}
        }
        if let (T::Id(n), T::Op(":=" | ":")) = (self.peek().clone(), self.at(1)) {
            let Some((g, true)) = self.globals.get(&format!("{}{n}", self.ns)).copied() else {
                return self.err("`:=` (derived values) only works at the top level");
            };
            self.i += 1;
            let ty = if self.op(":") { Some(self.annotation()?) } else { None };
            self.want(":=")?;
            let mut e = self.expr()?;
            if let Some(t) = ty {
                self.prog.global_types.insert(g, t.clone());
                e = E::Typed(Box::new(e), t);
            }
            self.end()?;
            return one(S::Derive(g, Rc::new(e)));
        }
        let e = self.expr()?;
        for (o, b) in [
            ("=", None),
            ("+=", Some(Op::Add)),
            ("-=", Some(Op::Sub)),
            ("*=", Some(Op::Mul)),
            ("/=", Some(Op::Div)),
            ("**=", Some(Op::Pow)),
        ] {
            if self.op(o) {
                if matches!(e, E::Derived(_)) {
                    return Err(Error::new(line, "derived values (`:=`) cannot be assigned"));
                }
                if !matches!(e, E::Local(_) | E::Global(_) | E::Field(_) | E::Index(..) | E::Member(..)) {
                    return Err(Error::new(line, "cannot assign to this expression"));
                }
                let r = self.expr()?;
                self.end()?;
                return one(S::Assign(e, b, r));
            }
        }
        self.end()?;
        one(S::Expr(e))
    }

    fn names(&mut self) -> R<Vec<Name>> {
        let mut v = vec![self.ident()?];
        while self.op(",") {
            v.push(self.ident()?)
        }
        Ok(v)
    }

    fn lets(&mut self, line: usize) -> R<Vec<St>> {
        let mut v = vec![];
        loop {
            let mut names = vec![self.ident()?];
            // `let a, b = pair` destructures; `let a = 1, b = 2` declares in sequence
            while self.is_op(",") {
                self.i += 1;
                names.push(self.ident()?)
            }
            let ty = if names.len() == 1 && self.op(":") { Some(self.annotation()?) } else { None };
            let mut e = if self.op("=") { self.expr()? } else { E::Lit(V::Nil) };
            if let Some(t) = &ty {
                e = E::Typed(Box::new(e), t.clone())
            }
            let top = self.frames.len() == 1 && self.frames[0].scopes.len() == 1;
            let class = self.frames.last().unwrap().class.clone().filter(|_| {
                let f = self.frames.last().unwrap();
                f.ctor && f.scopes.len() == 2
            });
            let field = class.as_ref().and_then(|c| c.iter().position(|f| *f == names[0]));
            if let (Some(k), 1) = (field, names.len()) {
                v.push(St { line, s: S::Assign(E::Field(k), None, e) })
            } else if top && names.len() == 1 {
                let g = self.global(&names[0], false);
                if let Some(t) = ty {
                    self.prog.global_types.insert(g, t);
                }
                v.push(St { line, s: S::Assign(E::Global(g), None, e) })
            } else {
                let slots: Vec<usize> = names.iter().map(|n| self.frames.last_mut().unwrap().add(n)).collect();
                if slots.len() == 1 {
                    if let Some(t) = ty {
                        self.frames.last_mut().unwrap().local_types.insert(slots[0], t);
                    }
                    v.push(St { line, s: S::Let(slots[0], e) })
                } else {
                    v.push(St { line, s: S::LetMany(slots.clone(), e) });
                    for (n, s) in names.iter().zip(slots) {
                        if top {
                            self.frames[0].scopes[0].retain(|x| x.0 != *n);
                            let g = self.global(n, false);
                            v.push(St { line, s: S::Assign(E::Global(g), None, E::Local(s)) })
                        } else if let Some(k) = class.as_ref().and_then(|c| c.iter().position(|f| f == n)) {
                            v.push(St { line, s: S::Assign(E::Field(k), None, E::Local(s)) })
                        }
                    }
                }
            }
            if !self.op(",") {
                break;
            }
        }
        self.end()?;
        Ok(v)
    }

    fn draw(&mut self, draw: bool) -> R<Rc<DrawSt>> {
        let line = self.line();
        self.i += 1;
        let mut what = self.expr()?;
        let (mut with, mut to, mut named) = (vec![], None, vec![]);
        loop {
            if self.word("with") || self.word("over") {
                loop {
                    with.push(self.expr()?);
                    if !(self.is_op(",") && !matches!((self.at(1), self.at(2)), (T::Id(_), T::Op(":")))) {
                        break;
                    }
                    self.i += 1
                }
            } else if self.word("to") {
                to = Some(self.expr()?)
            } else if self.op(",") {
                let n = self.ident()?;
                self.want(":")?;
                named.push((n, self.expr()?))
            } else {
                break;
            }
        }
        self.end()?;
        if draw && with.is_empty() {
            return Err(Error::new(line, "`draw` needs shaders: draw mesh with \"shader\""));
        }
        if draw {
            self.note_shaders(with.iter_mut())
        } else {
            self.note_shaders([&mut what].into_iter())
        }
        let scope = self.frames.last().unwrap().scopes.iter().flatten().cloned().collect();
        Ok(Rc::new(DrawSt { what, with, to, named, scope, line }))
    }

    // ------------------------------------------------------------ expressions

    pub fn expr(&mut self) -> R<E> {
        if let (T::Id(p), T::Op("->")) = (self.peek().clone(), self.at(1)) {
            self.i += 2;
            return self.lambda(vec![p.as_str().into()]);
        }
        if self.is_op("(") {
            // (a, b) -> body
            let mut k = 1;
            let mut ps: Vec<Name> = vec![];
            loop {
                match self.at(k) {
                    T::Id(p) => {
                        ps.push(p.as_str().into());
                        k += 1
                    }
                    T::Op(")") if ps.is_empty() => {}
                    _ => break,
                }
                match self.at(k) {
                    T::Op(",") => k += 1,
                    T::Op(")") => {
                        if matches!(self.at(k + 1), T::Op("->")) {
                            self.i += k + 2;
                            return self.lambda(ps);
                        }
                        break;
                    }
                    _ => break,
                }
            }
        }
        self.ternary()
    }

    fn ternary(&mut self) -> R<E> {
        let a = self.range()?;
        if self.is_word("if") {
            let save = self.i;
            self.i += 1;
            let c = self.range()?;
            if self.word("else") {
                let b = self.expr()?;
                return Ok(E::If(Box::new(c), Box::new(a), Box::new(b)));
            }
            self.i = save; // a comprehension filter, not a conditional
        }
        Ok(a)
    }

    fn range(&mut self) -> R<E> {
        let a = self.or()?;
        for (o, inc) in [("..=", true), ("..", false)] {
            if self.op(o) {
                let b = self.or()?;
                return Ok(E::Range(Box::new(a), Box::new(b), inc));
            }
        }
        Ok(a)
    }
    fn or(&mut self) -> R<E> {
        let mut a = self.and()?;
        while self.word("or") {
            a = E::Or(Box::new(a), Box::new(self.and()?))
        }
        Ok(a)
    }
    fn and(&mut self) -> R<E> {
        let mut a = self.not()?;
        while self.word("and") {
            a = E::And(Box::new(a), Box::new(self.not()?))
        }
        Ok(a)
    }
    fn not(&mut self) -> R<E> {
        if self.word("not") {
            return Ok(E::Not(Box::new(self.not()?)));
        }
        self.compare()
    }

    fn compare(&mut self) -> R<E> {
        let first = self.sum()?;
        let mut chain: Option<E> = None;
        let mut a = first;
        loop {
            let op = match self.peek() {
                T::Op("==") => Op::Eq,
                T::Op("!=") => Op::Ne,
                T::Op("<") => Op::Lt,
                T::Op(">") => Op::Gt,
                T::Op("<=") => Op::Le,
                T::Op(">=") => Op::Ge,
                T::Id(w) if w == "in" && chain.is_none() => Op::In,
                _ => {
                    return Ok(match chain {
                        Some(c) => c,
                        None => a,
                    })
                }
            };
            let st = self.i + 1;
            self.i = st;
            let b = if op == Op::In {
                let l = self.sum()?;
                for (o, inc) in [("..=", true), ("..", false)] {
                    if self.op(o) {
                        let h = self.sum()?;
                        return Ok(E::Bin(op, Box::new(a), Box::new(E::Range(Box::new(l), Box::new(h), inc))));
                    }
                }
                l
            } else {
                self.sum()?
            };
            let en = self.i;
            let c = E::Bin(op, Box::new(a), Box::new(b));
            chain = Some(match chain {
                Some(p) => E::And(Box::new(p), Box::new(c)),
                None => c,
            });
            if matches!(self.peek(), T::Op("<" | ">" | "<=" | ">=")) {
                self.i = st;
                a = self.sum()?;
                debug_assert!(self.i == en)
            }
            // a < b < c
            else {
                return Ok(chain.unwrap());
            }
        }
    }

    fn sum(&mut self) -> R<E> {
        let mut a = self.product()?;
        loop {
            let op = if self.op("+") {
                Op::Add
            } else if self.op("-") {
                Op::Sub
            } else {
                return Ok(a);
            };
            a = E::Bin(op, Box::new(a), Box::new(self.product()?));
        }
    }
    fn product(&mut self) -> R<E> {
        let mut a = self.unary()?;
        loop {
            let op = if self.op("*") {
                Op::Mul
            } else if self.op("/") {
                Op::Div
            } else if self.op("%") {
                Op::Mod
            } else {
                return Ok(a);
            };
            a = E::Bin(op, Box::new(a), Box::new(self.unary()?));
        }
    }
    fn unary(&mut self) -> R<E> {
        if self.op("-") {
            return Ok(match self.unary()? {
                E::Lit(V::Num(n)) => E::Lit(V::Num(-n)),
                e => E::Neg(Box::new(e)),
            });
        }
        self.op("+");
        let a = self.postfix()?;
        if self.op("**") {
            let b = self.unary()?;
            return Ok(E::Bin(Op::Pow, Box::new(a), Box::new(b)));
        }
        Ok(a)
    }

    fn args(&mut self) -> R<Args> {
        let mut a = Args::default();
        while !self.op(")") {
            if let (T::Id(n), T::Op(":")) = (self.peek().clone(), self.at(1)) {
                self.i += 2;
                a.named.push((n.into(), self.expr()?))
            } else {
                let e = self.expr()?;
                a.pos.push(if self.is_word("for") { self.clauses(e)? } else { e });
            }
            if !self.op(",") && !self.is_op(")") {
                let s = self.show();
                return self.err(format!("expected `,` or `)`, found {s}"));
            }
        }
        Ok(a)
    }

    fn postfix(&mut self) -> R<E> {
        let mut e = self.atom()?;
        loop {
            let line = self.line();
            if self.op("(") {
                let a = self.args()?;
                if matches!(&e,E::Lit(V::Builtin(b)) if matches!((self.builtin)("history"), Some(V::Builtin(h)) if h==*b))
                {
                    let [E::Global(g), _] = a.pos.as_slice() else {
                        return self.err("history needs a named pass and a vec2");
                    };
                    self.prog.history.insert(*g);
                }
                e = E::Call(Box::new(e), a, line)
            } else if self.op("[") {
                let i = self.expr()?;
                self.want("]")?;
                e = E::Index(Box::new(e), Box::new(i))
            } else if self.is_op(".") {
                self.i += 1;
                let n = self.ident()?;
                if self.op("(") {
                    let a = self.args()?;
                    e = E::Method(Box::new(e), n, a, line)
                } else {
                    let s = swizzle(&n);
                    e = E::Member(Box::new(e), n, s)
                }
            } else {
                return Ok(e);
            }
        }
    }

    /// Parse `for`/`if` clauses that trail a comprehension body already read. The body was parsed before its
    /// variables existed, so rewind and read it again once they do.
    fn comprehension(&mut self, start: usize) -> R<E> {
        let after = self.i;
        self.frames.last_mut().unwrap().scopes.push(vec![]);
        let mut cl = vec![];
        loop {
            if self.word("for") {
                let names = self.names()?;
                if !self.word("in") {
                    return self.err("expected `in`");
                }
                let it = self.range()?;
                let slots = names.iter().map(|n| self.frames.last_mut().unwrap().add(n)).collect();
                cl.push(Clause::For(slots, it));
            } else if self.word("if") {
                cl.push(Clause::If(self.or()?))
            } else {
                break;
            }
        }
        let end = self.i;
        self.i = start;
        let body = self.expr()?;
        if self.i != after {
            return self.err("could not parse the comprehension");
        }
        self.i = end;
        self.frames.last_mut().unwrap().scopes.pop();
        Ok(E::Comp(Box::new(body), cl))
    }
    fn clauses(&mut self, _: E) -> R<E> {
        self.err("wrap comprehensions in brackets: [x for x in xs]")
    }

    /// Index of the `for` that makes the bracket starting at `i` a comprehension.
    fn find_for(&self) -> Option<usize> {
        let (mut d, mut k) = (0, self.i);
        loop {
            match &self.t[k].0 {
                T::Op("(" | "[" | "{") => d += 1,
                T::Op(")" | "]" | "}") => {
                    if d == 0 {
                        return None;
                    }
                    d -= 1
                }
                T::Op(",") if d == 0 => return None,
                T::Id(w) if w == "for" && d == 0 => return Some(k),
                T::End => return None,
                _ => {}
            }
            k += 1;
        }
    }

    fn atom(&mut self) -> R<E> {
        let line = self.line();
        Ok(match self.next() {
            T::Num(n) => E::Lit(V::Num(n)),
            T::Color(c) => E::Lit(V::Vec(4, c)),
            T::Str(s, interp) => {
                if interp && s.contains('{') {
                    return self.format(&s, line);
                }
                self.prog.strings.push(s.clone());
                E::Lit(V::str(&s))
            }
            T::Op("(") => {
                let first = self.expr()?;
                if self.op(")") {
                    return Ok(first);
                }
                let mut v = vec![first];
                while self.op(",") {
                    if self.is_op(")") {
                        break;
                    }
                    v.push(self.expr()?)
                }
                self.want(")")?;
                if v.iter().all(|e| matches!(e, E::Lit(V::Num(_)))) && v.len() <= 4 {
                    let mut c = [0f32; 4];
                    for (k, e) in v.iter().enumerate() {
                        if let E::Lit(V::Num(n)) = e {
                            c[k] = *n as f32
                        }
                    }
                    return Ok(E::Lit(V::Vec(v.len() as u8, c)));
                }
                E::Vector(v)
            }
            T::Op("[") => {
                if let Some(k) = self.find_for() {
                    let st = self.i;
                    self.i = k;
                    let e = self.comprehension(st)?;
                    self.want("]")?;
                    return Ok(e);
                }
                let mut v = vec![];
                while !self.op("]") {
                    v.push(self.expr()?);
                    if !self.op(",") && !self.is_op("]") {
                        let s = self.show();
                        return self.err(format!("expected `,` or `]`, found {s}"));
                    }
                }
                E::List(v)
            }
            T::Op("{") => {
                let mut v = vec![];
                while !self.op("}") {
                    let k = match (self.peek().clone(), self.at(1)) {
                        (T::Id(n), T::Op(":")) => {
                            self.i += 1;
                            E::Lit(V::str(&n))
                        }
                        _ => self.expr()?,
                    };
                    self.want(":")?;
                    v.push((k, self.expr()?));
                    if !self.op(",") && !self.is_op("}") {
                        let s = self.show();
                        return self.err(format!("expected `,` or `}}`, found {s}"));
                    }
                }
                E::Map(v)
            }
            T::Id(n) => match n.as_str() {
                "true" => E::Lit(V::Bool(true)),
                "false" => E::Lit(V::Bool(false)),
                "nil" => E::Lit(V::Nil),
                "passes" => self.passes()?,
                _ => return self.resolve(&n),
            },
            _ => {
                self.i -= 1;
                let s = self.show();
                return self.err(format!("expected a value, found {s}"));
            }
        })
    }

    /// Remember string literals used as shader names.
    fn note_shaders<'e>(&mut self, v: impl Iterator<Item = &'e mut E>) {
        for e in v {
            match e {
                E::Lit(V::Str(s)) if !s.contains('\n') => {
                    let (name, suffix) = s.split_once(':').map_or((&**s, String::new()), |(n, e)| (n, format!(":{e}")));
                    if let Some(file) = self.sources.shaders.get(&format!("{}{name}", self.ns)) {
                        *s = format!("{file}{suffix}").into();
                    }
                    if !self.prog.shaders.iter().any(|x| x == &**s) {
                        self.prog.shaders.push(s.to_string());
                    }
                }
                E::If(_, a, b) => self.note_shaders([&mut **a, &mut **b].into_iter()),
                _ => (),
            }
        }
    }

    /// `passes "a" -> "b" -> label: "c"(size: (512, 512))`
    fn passes(&mut self) -> R<E> {
        let mut v = vec![];
        loop {
            let label = match (self.peek().clone(), self.at(1)) {
                (T::Id(n), T::Op(":")) => {
                    self.i += 2;
                    Some(n.as_str().into())
                }
                _ => None,
            };
            let mut p = PassLit { label, with: vec![self.atom()?], named: vec![] };
            while self.op("+") {
                p.with.push(self.atom()?)
            }
            if self.op("(") {
                p.named = self.args()?.named
            }
            self.note_shaders(p.with.iter_mut());
            v.push(p);
            if !self.op("->") {
                return Ok(E::Passes(v));
            }
        }
    }

    /// `"fps {f:1}"`: text with embedded expressions and optional decimal counts.
    fn format(&mut self, s: &str, line: usize) -> R<E> {
        let (mut parts, mut lit, mut it) = (vec![], String::new(), s.chars().peekable());
        while let Some(c) = it.next() {
            if c == '{' && it.peek() == Some(&'{') {
                it.next();
                lit.push('{');
                continue;
            }
            if c == '}' {
                if it.peek() == Some(&'}') {
                    it.next();
                }
                lit.push('}');
                continue;
            }
            if c != '{' {
                lit.push(c);
                continue;
            }
            let (mut src, mut d) = (String::new(), 0);
            for c in it.by_ref() {
                match c {
                    '(' | '[' | '{' => d += 1,
                    ')' | ']' => d -= 1,
                    '}' if d == 0 => break,
                    '}' => d -= 1,
                    _ => {}
                }
                src.push(c);
            }
            let prec = src
                .rsplit_once(':')
                .and_then(|(a, b)| Some((a.to_string(), b.trim().trim_start_matches('.').parse::<usize>().ok()?)));
            let (src, prec) = match prec {
                Some((a, p)) => (a, Some(p)),
                None => (src, None),
            };
            let toks = lex(&src)?.into_iter().map(|t| (t.0, line)).collect();
            let (t, i) = (std::mem::replace(&mut self.t, toks), std::mem::replace(&mut self.i, 0));
            let e = self.expr();
            self.t = t;
            self.i = i;
            parts.push((std::mem::take(&mut lit), Some((e?, prec))));
        }
        if !lit.is_empty() {
            parts.push((lit, None))
        }
        Ok(E::Fmt(parts))
    }
}

pub(crate) fn swizzle(n: &str) -> Option<Swizzle> {
    if n.is_empty() || n.len() > 4 {
        return None;
    }
    let mut s = Swizzle { n: n.len() as u8, ix: [0; 4] };
    for (k, c) in n.bytes().enumerate() {
        s.ix[k] = match c {
            b'x' | b'r' => 0,
            b'y' | b'g' => 1,
            b'z' | b'b' => 2,
            b'w' | b'a' => 3,
            _ => return None,
        }
    }
    Some(s)
}

fn draws(s: &S) -> bool {
    let any = |b: &[St]| b.iter().any(|s| draws(&s.s));
    match s {
        S::Draw(_) | S::Dispatch(_) | S::Run(_) | S::Gpu(_) => true,
        S::For(.., b) | S::While(_, b) => any(b),
        S::If(a, b) => a.iter().any(|x| any(&x.1)) || any(b),
        _ => false,
    }
}
