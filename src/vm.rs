//! The interpreter: walks the slot-resolved AST. Host state (input, files, GPU) hangs off `Vm` so built-ins can reach it.
mod loops;
mod render;
use crate::builtins::{self, TABLE};
use crate::gpu::{Draw, Gpu, PassDef, Passes};
use crate::host::Host;
use crate::lang::{ast::*, Error, R};
use crate::program::Place;
use crate::value::*;
use crate::{canonical, ops};
use std::collections::HashMap;
use std::rc::Rc;

enum Flow {
    Next,
    Return(V),
    Break,
    Continue,
}

struct Derived {
    expr: Rc<E>,
    value: V,
    deps: Option<Vec<(usize, u64)>>,
    fresh: bool,
}

pub type NativeFn = Rc<dyn Fn(&mut Vm, &CallArgs) -> R<V>>;

pub struct Vm {
    loops: HashMap<usize, loops::Plan>,
    shaders: render::Cache,
    pub prog: Rc<Program>,
    pub globals: Vec<V>,
    versions: Vec<u64>,
    derived: HashMap<usize, Derived>,
    stack: Vec<V>,
    active: Vec<Rc<FnDef>>,
    this: Vec<Rc<Obj>>,
    /// Dependency recorders for derived values being evaluated; `None` once something volatile was read.
    track: Vec<Option<Vec<(usize, u64)>>>,
    memo: HashMap<(usize, Vec<Key>), V>,
    memo_order: std::collections::VecDeque<(usize, Vec<Key>)>,
    memo_cost: usize,
    depth: usize,
    names: HashMap<Rc<str>, usize>,
    canon: HashMap<String, usize>,
    pub host: Host,
    pub gpu: Option<Gpu>,
    pub line: usize,
    /// Functions handed to timers.
    pub callbacks: Vec<V>,
}

/// Memoised results are dropped oldest first beyond this many numbers.
const MEMO_LIMIT: usize = 20_000_000;
fn cost(v: &V) -> usize {
    8 + match v {
        V::List(l) => match &*l.data.borrow() {
            Items::Nums(v) => v.len(),
            Items::Vecs(_, v) => v.len() / 2,
            Items::Any(v) => v.iter().map(cost).sum(),
        },
        V::Map(m) => m.vals.borrow().iter().map(cost).sum(),
        V::Native(_) => 1000,
        _ => 0,
    }
}

impl Vm {
    pub fn new(prog: Program) -> Vm {
        let n = prog.globals.len();
        let mut globals = vec![V::Nil; n];
        for (g, f) in &prog.fns {
            globals[*g] = V::Fn(Rc::new(Closure { def: f.clone(), caught: vec![], this: None }))
        }
        for (g, c) in &prog.classes {
            globals[*g] = V::Class(c.clone())
        }
        let names: HashMap<_, _> = prog.globals.iter().cloned().enumerate().map(|(i, n)| (n, i)).collect();
        let canon = prog.globals.iter().enumerate().map(|(i, n)| (canonical(n), i)).collect();
        let mut host = Host::default();
        for (path, src) in &prog.embedded {
            host.files.insert(path.clone(), Rc::new(src.as_bytes().to_vec()));
        }
        Vm {
            loops: Default::default(),
            shaders: Default::default(),
            prog: Rc::new(prog),
            globals,
            versions: vec![0; n],
            derived: HashMap::new(),
            stack: vec![],
            active: vec![],
            this: vec![],
            track: vec![],
            memo: HashMap::new(),
            memo_order: Default::default(),
            memo_cost: 0,
            depth: 0,
            names,
            canon,
            host,
            gpu: None,
            line: 0,
            callbacks: vec![],
        }
    }

    /// Run a parameterless definition (main, a handler, the frame body).
    pub fn run(&mut self, f: &Rc<FnDef>) -> R<V> {
        self.stack.clear();
        self.this.clear();
        self.track.clear();
        self.depth = 0;
        self.exec_fn(f, 0)
    }
    pub fn main(&mut self) -> R<()> {
        let p = self.prog.clone();
        // A GLSL pass flips the entire presentation target. Pick its convention
        // before compiling the first script draw, independent of draw order.
        self.host.bottom_left = p.shaders.iter().any(|name| {
            let path = name.split(':').next().unwrap();
            if path.ends_with(".wgsl") {
                return false;
            }
            if [".vert", ".frag", ".glsl"].iter().any(|ext| path.ends_with(ext)) {
                return true;
            }
            let exists = |ext: &str| {
                self.host.files.contains_key(&format!("shaders/{path}.{ext}"))
                    || self.host.files.contains_key(&format!("{path}.{ext}"))
            };
            !exists("wgsl") && ["glsl", "vert", "frag"].iter().any(|ext| exists(ext))
        });
        for q in &p.params {
            self.stack.clear();
            self.globals[q.global] = self.eval(&q.init, 0).map_err(|e| at(e, q.line))?;
        }
        if let Some(m) = &p.main {
            self.run(m)?;
        }
        Ok(())
    }
    /// Fire every handler of an event whose filter accepts `what` (handlers without a filter always match).
    pub fn fire(&mut self, event: &str, what: &str) -> R<bool> {
        let p = self.prog.clone();
        let mut hit = false;
        for h in p.handlers.iter().filter(|h| {
            &*h.event == event
                && (h.filter.is_empty()
                    || h.filter.iter().any(|f| matches!(f, V::Str(s) if s.eq_ignore_ascii_case(what))))
        }) {
            hit = true;
            self.run(&h.body)?;
        }
        Ok(hit)
    }
    /// What a settings panel needs to show for each `param`.
    pub fn params(&mut self) -> Vec<serde_json::Value> {
        let p = self.prog.clone();
        let json = |v: &V| match v {
            V::Num(n) => serde_json::json!(n),
            V::Bool(b) => serde_json::json!(b),
            v => serde_json::json!(v.to_string()),
        };
        p.params.iter().map(|q| {
            self.stack.clear();
            let mut o = serde_json::json!({ "name": &*p.globals[q.global], "label": q.label, "value": json(&self.globals[q.global]) });
            if let Some((a, b)) = &q.range { if let (Ok(a), Ok(b)) = (self.eval(a, 0), self.eval(b, 0)) { o["min"] = json(&a); o["max"] = json(&b) } }
            if let Some(e) = &q.options { if let Ok(V::List(l)) = self.eval(e, 0) { o["options"] = l.data.borrow().iter().map(|v| json(&v)).collect() } }
            o
        }).collect()
    }
    /// Set a `param`: the number itself, 0/1 for a checkbox, or the index of an option.
    pub fn set_param(&mut self, name: &str, x: f64) -> R<bool> {
        let p = self.prog.clone();
        let Some(q) = p.params.iter().find(|q| &*p.globals[q.global] == name) else { return Ok(false) };
        self.stack.clear();
        let v = match &q.options {
            Some(e) => ops::index(&self.eval(e, 0)?, &V::Num(x))?,
            None if matches!(self.globals[q.global], V::Bool(_)) => V::Bool(x != 0.0),
            None => V::Num(x),
        };
        if let Some(t) = p.global_types.get(&q.global) {
            t.check(&v, name).map_err(|e| at(e, q.line))?;
        }
        self.set_global(name, v);
        self.fire("change", name)?;
        Ok(true)
    }
    pub fn set_global(&mut self, name: &str, v: V) -> bool {
        match self.names.get(name) {
            Some(i) => {
                if self.prog.global_types.get(i).is_some_and(|t| t.check(&v, name).is_err()) {
                    return false;
                }
                self.globals[*i] = v;
                self.versions[*i] += 1;
                true
            }
            None => false,
        }
    }

    /// Look a shader-side name up in script scope: exact name first, then ignoring `u`/`a`/`m` prefixes, case and `_`.
    /// `write` means the GPU is about to change the value, so anyone else holding the list gets to keep the old contents.
    fn lookup(&mut self, ns: &str, name: &str, scope: &[(Name, usize)], fp: usize, write: bool) -> R<Option<V>> {
        let c = canonical(name);
        let take = |v: &mut V| {
            if let (true, V::List(l)) = (write, &mut *v) {
                ops::own_gpu(l)
            }
            v.clone()
        };
        for exact in [true, false] {
            let same = |n: &str| if exact { n == name } else { canonical(n) == c };
            if let Some(s) = scope.iter().rev().find(|s| same(&s.0)) {
                return Ok(Some(take(&mut self.stack[fp + s.1])));
            }
            if let Some(o) = self.this.last() {
                if let Some(i) = o.class.fields.iter().position(|f| same(f)) {
                    return Ok(Some(take(&mut o.fields.borrow_mut()[i])));
                }
            }
            let g = if ns.is_empty() {
                if exact {
                    self.names.get(name)
                } else {
                    self.canon.get(&c)
                }
            } else if exact {
                self.names.get(format!("{ns}{name}").as_str())
            } else {
                self.canon.get(&format!("{}{c}", canonical(ns)))
            }
            .copied();
            if let Some(g) = g {
                let v = if self.derived.contains_key(&g) { self.derive(g)? } else { take(&mut self.globals[g]) };
                if !matches!(v, V::Fn(_) | V::Class(_)) {
                    return Ok(Some(v));
                }
            }
        }
        Ok(None)
    }

    // ------------------------------------------------------------ statements

    fn exec_fn(&mut self, f: &Rc<FnDef>, fp: usize) -> R<V> {
        self.depth += 1;
        if self.depth > 300 {
            self.depth = 0;
            return Err(Error::new(self.line, format!("`{}` recursed more than 300 deep", f.name)));
        }
        self.stack.resize(fp + f.slots, V::Nil);
        self.active.push(f.clone());
        let r = if let [St { s: S::Return(Some(e)), line }] = &f.body[..] {
            self.eval(e, fp).map_err(|e| at(e, *line))
        } else {
            self.block(&f.body, fp).map(|f| if let Flow::Return(v) = f { v } else { V::Nil })
        };
        self.active.pop();
        self.stack.truncate(fp);
        self.depth = self.depth.saturating_sub(1);
        let value = r?;
        if let Some(t) = &f.return_type {
            t.check(&value, &f.name).map_err(|e| at(e, f.body.last().map_or(0, |s| s.line)))?;
        }
        Ok(value)
    }

    fn block(&mut self, b: &[St], fp: usize) -> R<Flow> {
        for st in b {
            match self.stmt(&st.s, fp) {
                Ok(Flow::Next) => {}
                Ok(f) => return Ok(f),
                Err(e) => return Err(at(e, st.line)),
            }
        }
        Ok(Flow::Next)
    }

    fn stmt(&mut self, s: &S, fp: usize) -> R<Flow> {
        match s {
            S::Expr(e) => {
                self.eval(e, fp)?;
            }
            S::Let(k, e) => {
                let v = self.eval(e, fp)?;
                self.stack[fp + k] = v
            }
            S::LetMany(ks, e) => {
                let v = self.eval(e, fp)?;
                self.unpack(ks, &v, fp)?
            }
            S::Assign(l, op, r) => {
                let v = self.eval(r, fp)?;
                match op {
                    None => self.assign(l, v, fp)?,
                    Some(op) => self.modify(l, fp, &mut |_, x| {
                        let new = ops::bin(*op, x, &v)?;
                        // keep the list's identity (and its GPU buffer) when nobody else holds it
                        if let (V::List(a), V::List(b)) = (&mut *x, &new) {
                            if std::rc::Rc::strong_count(a) == 1 {
                                let d = b.data.replace(Items::Nums(vec![]));
                                a.edit(|x| *x = d);
                                return Ok(());
                            }
                        }
                        *x = new;
                        Ok(())
                    })?,
                }
            }
            S::Derive(g, e) => {
                self.derived.insert(*g, Derived { expr: e.clone(), value: V::Nil, deps: None, fresh: false });
            }
            S::If(arms, other) => {
                for (c, b) in arms {
                    if self.eval(c, fp)?.truthy() {
                        return self.block(b, fp);
                    }
                }
                return self.block(other, fp);
            }
            S::For(slots, it, body) => {
                let it = self.eval(it, fp)?;
                let mut out = Flow::Next;
                self.iterate(&it, slots.len(), &mut |vm, v, i| {
                    vm.bind(slots, v, i, fp)?;
                    Ok(match vm.block(body, fp)? {
                        Flow::Break => false,
                        Flow::Return(v) => {
                            out = Flow::Return(v);
                            false
                        }
                        _ => true,
                    })
                })?;
                return Ok(out);
            }
            S::While(c, b) => {
                while self.eval(c, fp)?.truthy() {
                    match self.block(b, fp)? {
                        Flow::Break => break,
                        f @ Flow::Return(_) => return Ok(f),
                        _ => {}
                    }
                }
            }
            S::Return(e) => {
                return Ok(Flow::Return(match e {
                    Some(e) => self.eval(e, fp)?,
                    None => V::Nil,
                }))
            }
            S::Break => return Ok(Flow::Break),
            S::Continue => return Ok(Flow::Continue),
            S::Draw(d) => self.draw(d, fp, DrawKind::Draw)?,
            S::Gpu(l) => self.gpu_loop(l, fp)?,
            S::Dispatch(d) => self.draw(d, fp, DrawKind::Dispatch)?,
            S::Run(d) => self.draw(d, fp, DrawKind::Run)?,
        }
        Ok(Flow::Next)
    }

    /// Loop variables: `for x`, `for i, x` (index or key first), or destructuring: `for a, b, c in triples`, `for i, a, b in pairs`.
    fn bind(&mut self, slots: &[usize], v: V, i: V, fp: usize) -> R<()> {
        match slots {
            [a] => self.stack[fp + a] = v,
            [a, b] => {
                self.stack[fp + a] = i;
                self.stack[fp + b] = v
            }
            [a, rest @ ..] => {
                let len = match &v {
                    V::Vec(n, _) => *n as usize,
                    V::List(l) => l.data.borrow().len(),
                    _ => 0,
                };
                if len == rest.len() {
                    self.stack[fp + a] = i;
                    self.unpack(rest, &v, fp)?
                } else {
                    self.unpack(slots, &v, fp)?
                }
            }
            [] => {}
        }
        Ok(())
    }
    fn unpack(&mut self, ks: &[usize], v: &V, fp: usize) -> R<()> {
        let parts: Vec<V> = match v {
            V::List(l) => l.data.borrow().iter().collect(),
            V::Vec(n, c) => c[..*n as usize].iter().map(|x| V::Num(*x as f64)).collect(),
            v => return self.err(format!("cannot unpack {}", v.kind())),
        };
        if parts.len() < ks.len() {
            return self.err(format!("expected {} values, got {}", ks.len(), parts.len()));
        }
        for (k, p) in ks.iter().zip(parts) {
            self.stack[fp + k] = p
        }
        Ok(())
    }

    pub fn err<T>(&self, m: impl Into<String>) -> R<T> {
        Err(Error::new(0, m))
    }

    /// Call `f(vm, item, index-or-key)` for each element until it returns false.
    pub fn iterate(&mut self, it: &V, _n: usize, f: &mut dyn FnMut(&mut Vm, V, V) -> R<bool>) -> R<()> {
        match it {
            V::Num(n) => {
                let mut i = 0.0;
                while i < *n {
                    if !f(self, V::Num(i), V::Num(i))? {
                        break;
                    }
                    i += 1.0
                }
            }
            V::List(l) => {
                let mut i = 0;
                loop {
                    let v = {
                        let d = l.data.borrow();
                        if i >= d.len() {
                            break;
                        }
                        d.get(i)
                    };
                    if !f(self, v, V::Num(i as f64))? {
                        break;
                    }
                    i += 1
                }
            }
            V::Map(m) => {
                let (ks, vs) = (m.keys.borrow().clone(), m.vals.borrow().clone());
                for (k, v) in ks.into_iter().zip(vs) {
                    if !f(self, v, k)? {
                        break;
                    }
                }
            }
            V::Vec(n, c) => {
                for i in 0..*n as usize {
                    if !f(self, V::Num(c[i] as f64), V::Num(i as f64))? {
                        break;
                    }
                }
            }
            V::Nil => {}
            v => return self.err(format!("cannot loop over {}", v.kind())),
        }
        Ok(())
    }

    fn assign(&mut self, l: &E, v: V, fp: usize) -> R<()> {
        if let E::Index(o, i) = l {
            // store without reading the old element first
            let i = self.eval(i, fp)?;
            return self.modify(o, fp, &mut |_, c| ops::set_index(c, &i, v.clone()));
        }
        let mut v = Some(v);
        self.modify(l, fp, &mut |_, x| {
            *x = v.take().unwrap();
            Ok(())
        })
    }
    /// Run `f` on the storage behind an assignable expression. The value is moved out while `f` runs, so
    /// lists that nobody else holds are edited in place and shared ones are copied first.
    fn modify(&mut self, place: &E, fp: usize, f: &mut dyn FnMut(&mut Vm, &mut V) -> R<()>) -> R<()> {
        match place {
            E::Local(k) => {
                let mut v = std::mem::take(&mut self.stack[fp + k]);
                let r = f(self, &mut v);
                self.stack[fp + k] = v;
                r?;
                if let Some(def) = self.active.last() {
                    if let Some(t) = def.local_types.get(k).or_else(|| def.param_types.get(*k)?.as_ref()) {
                        t.check(&self.stack[fp + k], "assignment")?;
                    }
                }
                Ok(())
            }
            E::Global(g) => {
                let mut v = std::mem::take(&mut self.globals[*g]);
                let r = f(self, &mut v);
                self.globals[*g] = v;
                self.versions[*g] += 1;
                r?;
                if let Some(t) = self.prog.global_types.get(g) {
                    t.check(&self.globals[*g], &self.prog.globals[*g])?;
                }
                Ok(())
            }
            E::Field(k) => {
                let o = self.this.last().cloned().expect("field outside a method");
                let mut v = std::mem::take(&mut o.fields.borrow_mut()[*k]);
                let r = f(self, &mut v);
                o.fields.borrow_mut()[*k] = v;
                r?;
                o.check_field(*k)
            }
            E::Index(o, i) => {
                let i = self.eval(i, fp)?;
                self.modify(o, fp, &mut |vm, c| {
                    let mut x = match (&mut *c, &i) {
                        (V::List(l), V::Num(n)) => {
                            let k = ops::position(*n, l.data.borrow().len())?;
                            ops::own(l);
                            let mut d = l.data.borrow_mut();
                            match &mut *d {
                                Items::Any(v) => std::mem::take(&mut v[k]),
                                d => d.get(k),
                            }
                        }
                        (V::Map(m), k) => {
                            ops::own_map(m);
                            m.get(k).unwrap_or(V::Nil)
                        }
                        (c, i) => ops::index(c, i)?,
                    };
                    let r = f(vm, &mut x);
                    ops::set_index(c, &i, x)?;
                    r
                })
            }
            E::Member(o, name, sw) => self.modify(o, fp, &mut |vm, c| match c {
                V::Obj(x) => {
                    let Some(k) = x.class.fields.iter().position(|f| f == name) else {
                        return ops::err(format!("{} has no field `{name}`", x.class.name));
                    };
                    let mut v = std::mem::take(&mut x.fields.borrow_mut()[k]);
                    let r = f(vm, &mut v);
                    x.fields.borrow_mut()[k] = v;
                    r?;
                    x.check_field(k)
                }
                V::Vec(..) => {
                    let Some((s, mut v)) = sw.and_then(|s| Some((s, ops::swizzle(c, s.n, s.ix)?))) else {
                        return ops::err(format!("{} has no `{name}`", c.kind()));
                    };
                    f(vm, &mut v)?;
                    ops::set_swizzle(c, s.n, s.ix, &v)
                }
                V::Map(m) => {
                    let k = V::Str(name.clone());
                    let mut v = m.get(&k).unwrap_or(V::Nil);
                    let r = f(vm, &mut v);
                    ops::own_map(m).set(k, v);
                    r
                }
                V::Native(x) => {
                    let mut v = x.get(name).unwrap_or(V::Nil);
                    f(vm, &mut v)?;
                    if x.set(name, v) {
                        Ok(())
                    } else {
                        ops::err(format!("cannot set `{name}` on a {}", x.kind()))
                    }
                }
                c => ops::err(format!("cannot set `{name}` on {}", c.kind())),
            }),
            e => {
                let mut v = self.eval(e, fp)?;
                f(self, &mut v)
            }
        }
    }
    fn touch(&mut self, e: &E) {
        match e {
            E::Global(g) if self.track.is_empty() => self.versions[*g] += 1,
            E::Index(o, _) | E::Member(o, ..) => self.touch(o),
            _ => {}
        }
    }

    fn derive(&mut self, g: usize) -> R<V> {
        let d = self
            .derived
            .get(&g)
            .ok_or_else(|| Error::new(0, format!("`{}` is used before it is defined", self.prog.globals[g])))?;
        let ok = d.fresh
            && d.deps.as_ref().is_some_and(|v| {
                v.iter().all(|(g, ver)| if self.derived.contains_key(g) { true } else { self.versions[*g] == *ver })
            });
        if ok {
            // nested derived values keep their own freshness; their version moves when they recompute
            let nested: Vec<(usize, u64)> =
                d.deps.as_ref().unwrap().iter().filter(|x| self.derived.contains_key(&x.0)).copied().collect();
            let v = d.value.clone();
            let mut same = true;
            for (n, ver) in nested {
                self.derive(n)?;
                same &= self.versions[n] == ver
            }
            if same {
                self.note(g);
                return Ok(v);
            }
        }
        let e = self.derived[&g].expr.clone();
        self.track.push(Some(vec![]));
        let fp = self.stack.len();
        let slots = self.prog.main.as_ref().map_or(0, |m| m.slots);
        self.stack.resize(fp + slots, V::Nil);
        let v = self.eval(&e, fp);
        self.stack.truncate(fp);
        let deps = self.track.pop().unwrap();
        let v = v?;
        if deps.is_none() {
            if let Some(t) = self.track.last_mut() {
                *t = None
            }
        }
        self.versions[g] += 1;
        let d = self.derived.get_mut(&g).unwrap();
        (d.value, d.deps, d.fresh) = (v.clone(), deps, true);
        self.note(g);
        Ok(v)
    }
    fn note(&mut self, g: usize) {
        let v = self.versions[g];
        if let Some(Some(t)) = self.track.last_mut() {
            if !t.iter().any(|x| x.0 == g) {
                t.push((g, v))
            }
        }
    }
    fn volatile(&mut self) {
        if let Some(t) = self.track.last_mut() {
            *t = None
        }
    }

    // ------------------------------------------------------------ expressions

    pub fn eval(&mut self, e: &E, fp: usize) -> R<V> {
        Ok(match e {
            E::Typed(e, t) => {
                let v = self.eval(e, fp)?;
                t.check(&v, "initializer")?;
                v
            }
            E::Lit(v) => v.clone(),
            E::Local(k) => self.stack[fp + k].clone(),
            E::Global(g) => {
                if !self.track.is_empty() {
                    self.note(*g);
                    if matches!(&self.globals[*g], V::Obj(_))
                        || matches!(&self.globals[*g], V::Native(x) if x.mutable())
                    {
                        self.volatile()
                    }
                }
                self.globals[*g].clone()
            }
            E::Derived(g) => self.derive(*g)?,
            E::Field(k) => {
                let o = self.this.last().expect("field outside a method");
                let v = o.fields.borrow()[*k].clone();
                v
            }
            E::This => self.this.last().map_or(V::Nil, |o| V::Obj(o.clone())),
            E::Var(n) if &**n == "fragCoord" => return self.err("fragCoord requires a fragment shader"),
            E::Var(n) => self.var(n),
            E::Bin(op, a, b) => {
                if let (Op::In, E::Range(l, h, inc)) = (op, &**b) {
                    let (x, l, h) = (self.eval(a, fp)?, self.eval(l, fp)?, self.eval(h, fp)?);
                    return match (x.num(), l.num(), h.num()) {
                        (Some(x), Some(l), Some(h)) => Ok(V::Bool(x >= l && (x < h || (*inc && x <= h)))),
                        _ => self.err("ranges hold numbers"),
                    };
                }
                let (a, b) = (self.eval(a, fp)?, self.eval(b, fp)?);
                ops::bin(*op, &a, &b)?
            }
            E::And(a, b) => {
                let a = self.eval(a, fp)?;
                if a.truthy() {
                    self.eval(b, fp)?
                } else {
                    a
                }
            }
            E::Or(a, b) => {
                let a = self.eval(a, fp)?;
                if a.truthy() {
                    a
                } else {
                    self.eval(b, fp)?
                }
            }
            E::Not(a) => V::Bool(!self.eval(a, fp)?.truthy()),
            E::Neg(a) => ops::neg(&self.eval(a, fp)?)?,
            E::If(c, a, b) => {
                if self.eval(c, fp)?.truthy() {
                    self.eval(a, fp)?
                } else {
                    self.eval(b, fp)?
                }
            }
            E::Vector(v) => {
                let mut p = Vec::with_capacity(v.len());
                for e in v {
                    p.push(self.eval(e, fp)?)
                }
                ops::vector(&p)?
            }
            E::List(v) => {
                let mut o = Vec::with_capacity(v.len());
                for e in v {
                    o.push(self.eval(e, fp)?)
                }
                V::list(o)
            }
            E::Map(v) => {
                let m = Map::default();
                for (k, x) in v {
                    let k = self.eval(k, fp)?;
                    m.set(k, self.eval(x, fp)?)
                }
                V::Map(Rc::new(m))
            }
            E::Comp(body, cl) => {
                let mut out = Items::Any(vec![]);
                self.comp(body, cl, fp, &mut out)?;
                V::List(Rc::new(List::new(out)))
            }
            E::Range(a, b, inc) => match (self.eval(a, fp)?, self.eval(b, fp)?) {
                (V::Num(a), V::Num(b)) => {
                    let n = ((b - a).ceil() + if *inc && (b - a).fract() == 0.0 { 1.0 } else { 0.0 }).max(0.0) as usize;
                    V::nums((0..n).map(|i| a + i as f64).collect())
                }
                _ => return self.err("a range runs between two numbers"),
            },
            E::Fmt(parts) => {
                use std::fmt::Write;
                let mut s = String::new();
                for (lit, x) in parts {
                    s += lit;
                    if let Some((e, prec)) = x {
                        let v = self.eval(e, fp)?;
                        match (v.num(), prec) {
                            (Some(n), Some(p)) if !matches!(v, V::Bool(_)) => write!(s, "{n:.p$}").unwrap(),
                            _ => write!(s, "{v}").unwrap(),
                        }
                    }
                }
                V::str(&s)
            }
            E::Index(o, i) => {
                let o = self.eval(o, fp)?;
                if let E::Range(a, b, inc) = &**i {
                    let (a, b) = (self.eval(a, fp)?.num(), self.eval(b, fp)?.num());
                    return ops::slice(&o, a, b, *inc);
                }
                ops::index(&o, &self.eval(i, fp)?)?
            }
            E::Passes(list) => {
                let mut out = vec![];
                for p in list {
                    let mut names = vec![];
                    for e in &p.with {
                        names.push(self.eval(e, fp)?)
                    }
                    let programs = vec![names_of(&names).map_err(|e| Error::new(0, e))?];
                    let get = |n: &str| p.named.iter().find(|x| &*x.0 == n).map(|x| &x.1);
                    let size = match get("size") {
                        Some(e) => match self.eval(e, fp)? {
                            V::Vec(2, c) => Some((c[0] as u32, c[1] as u32)),
                            V::Num(n) => Some((n as u32, n as u32)),
                            v => return self.err(format!("a pass `size` is (width, height), got {}", v.kind())),
                        },
                        None => None,
                    };
                    let label =
                        p.label.as_ref().map_or_else(|| programs[0].last().unwrap().to_string(), |l| l.to_string());
                    out.push(PassDef { label, programs, size, depth: false });
                }
                V::native(Passes::new(out))
            }
            E::Member(o, n, sw) => {
                let o = self.eval(o, fp)?;
                self.member(&o, n, *sw)?
            }
            E::Lambda(f) => {
                let caught = f.captures.iter().map(|c| self.stack[fp + c.0].clone()).collect();
                V::Fn(Rc::new(Closure { def: f.clone(), caught, this: self.this.last().cloned() }))
            }
            E::Call(f, a, line) => {
                if let (E::Lit(V::Builtin(b)), [x], []) = (&**f, &a.pos[..], &a.named[..]) {
                    if let Some(m) = TABLE[*b as usize].math {
                        let x = self.eval(x, fp)?;
                        return ops::map1(m, &x, TABLE[*b as usize].name).map_err(|e| at(e, *line));
                    }
                }
                let f = self.eval(f, fp)?;
                if let V::Fn(c) = &f {
                    if a.named.is_empty() {
                        // push arguments straight onto the new frame
                        let nf = self.stack.len();
                        for x in &a.pos {
                            let v = self.eval(x, fp)?;
                            self.stack.push(v)
                        }
                        return self.enter(c, nf, a.pos.len()).map_err(|e| at(e, *line));
                    }
                }
                let args = self.args(a, fp, *line)?;
                self.call(&f, args).map_err(|e| at(e, *line))?
            }
            E::Method(o, n, a, line) => {
                let recv = self.eval(o, fp)?;
                if let V::Obj(x) = &recv {
                    if let Some(m) = x.class.methods.get().unwrap().iter().find(|m| m.name == *n).cloned() {
                        let args = self.args(a, fp, *line)?;
                        self.this.push(x.clone());
                        let r = self.call_def(&m, &[], args);
                        self.this.pop();
                        self.touch(o);
                        return r.map_err(|e| at(e, *line));
                    }
                }
                let mut args = Some(self.args(a, fp, *line)?);
                if matches!(recv, V::List(_) | V::Map(_)) && builtins::MUTATORS.contains(&&**n) {
                    drop(recv); // so the list is not shared while it is edited
                    let mut out = V::Nil;
                    self.modify(o, fp, &mut |_, c| {
                        out = builtins::mutate(c, n, args.take().unwrap())?;
                        Ok(())
                    })
                    .map_err(|e| at(e, *line))?;
                    return Ok(out);
                }
                let r = self.method(&recv, n, args.unwrap()).map_err(|e| at(e, *line))?;
                if matches!(recv, V::Native(_) | V::Obj(_)) {
                    self.touch(o)
                }
                r
            }
        })
    }

    fn comp(&mut self, body: &E, cl: &[Clause], fp: usize, out: &mut Items) -> R<()> {
        match cl.split_first() {
            None => {
                let v = self.eval(body, fp)?;
                out.push(v);
                Ok(())
            }
            Some((Clause::If(c), rest)) => {
                if self.eval(c, fp)?.truthy() {
                    self.comp(body, rest, fp, out)?
                }
                Ok(())
            }
            Some((Clause::For(slots, it), rest)) => {
                if let (E::Range(a, b, inc), [s]) = (it, &slots[..]) {
                    // count without building a list
                    let (a, b) = (self.eval(a, fp)?, self.eval(b, fp)?);
                    let (Some(mut a), Some(b)) = (a.num(), b.num()) else {
                        return self.err("a range runs between two numbers");
                    };
                    while a < b || (*inc && a <= b) {
                        self.stack[fp + s] = V::Num(a);
                        self.comp(body, rest, fp, out)?;
                        a += 1.0
                    }
                    return Ok(());
                }
                let it = self.eval(it, fp)?;
                self.iterate(&it, slots.len(), &mut |vm, v, i| {
                    vm.bind(slots, v, i, fp)?;
                    vm.comp(body, rest, fp, out)?;
                    Ok(true)
                })
            }
        }
    }

    fn args(&mut self, a: &Args, fp: usize, line: usize) -> R<CallArgs> {
        let mut c = CallArgs { pos: Vec::with_capacity(a.pos.len()), named: Vec::with_capacity(a.named.len()), line };
        for e in &a.pos {
            c.pos.push(self.eval(e, fp)?)
        }
        for (n, e) in &a.named {
            c.named.push((n.clone(), self.eval(e, fp)?))
        }
        Ok(c)
    }

    /// Call any callable with positional arguments; what built-ins use for callbacks.
    pub fn apply(&mut self, f: &V, args: &[V]) -> R<V> {
        if let V::Fn(c) = f {
            let nf = self.stack.len();
            self.stack.extend_from_slice(args);
            return self.enter(c, nf, args.len());
        }
        self.call(f, CallArgs { pos: args.to_vec(), ..Default::default() })
    }

    pub fn call(&mut self, f: &V, args: CallArgs) -> R<V> {
        match f {
            V::Fn(c) => {
                if let Some(t) = &c.this {
                    self.this.push(t.clone())
                }
                let r = self.call_def(&c.def.clone(), &c.caught, args);
                if c.this.is_some() {
                    self.this.pop();
                }
                r
            }
            V::Builtin(b) => {
                let t = &TABLE[*b as usize];
                if t.volatile {
                    self.volatile()
                }
                builtins::call(self, t, &args)
            }
            V::Class(c) => {
                let o =
                    Rc::new(Obj { class: c.clone(), fields: std::cell::RefCell::new(vec![V::Nil; c.fields.len()]) });
                self.this.push(o.clone());
                let r = self.call_def(&c.init.clone(), &[], args);
                self.this.pop();
                r.map(|_| V::Obj(o))
            }
            v => self.err(format!("{} is not callable", v.kind())),
        }
    }

    fn call_def(&mut self, d: &Rc<FnDef>, caught: &[V], args: CallArgs) -> R<V> {
        let nf = self.stack.len();
        let n = args.pos.len();
        if args.named.is_empty() {
            self.stack.extend(args.pos);
            return self.enter_def(d, caught, nf, n);
        }
        if n > d.params.len() {
            return self.err(format!("`{}` takes {} arguments, got {n}", d.name, d.params.len()));
        }
        for (n, _) in &args.named {
            if !d.params.iter().any(|p| p.0 == *n) {
                return self.err(format!("`{}` has no parameter `{n}`", d.name));
            }
        }
        let mut given: Vec<Option<V>> = args.pos.into_iter().map(Some).collect();
        given.resize(d.params.len(), None);
        for (n, v) in args.named {
            let i = d.params.iter().position(|p| p.0 == n).unwrap();
            given[i] = Some(v)
        }
        self.stack.resize(nf + d.slots.max(d.params.len()), V::Nil);
        for (i, g) in given.into_iter().enumerate() {
            let v = match (g, &d.params[i].1) {
                (Some(v), _) => v,
                (None, Some(e)) => self.eval(e, nf)?,
                _ => return self.err(format!("`{}` needs `{}`", d.name, d.params[i].0)),
            };
            self.stack[nf + i] = v;
        }
        self.enter_def(d, caught, nf, d.params.len())
    }
    fn enter(&mut self, c: &Rc<Closure>, nf: usize, n: usize) -> R<V> {
        if let Some(t) = &c.this {
            self.this.push(t.clone())
        }
        let r = self.enter_def(&c.def, &c.caught, nf, n);
        if c.this.is_some() {
            self.this.pop();
        }
        r
    }
    /// `n` arguments already sit at `nf`; fill defaults and captures, then run.
    fn enter_def(&mut self, d: &Rc<FnDef>, caught: &[V], nf: usize, n: usize) -> R<V> {
        if n > d.params.len() {
            if &*d.name != "lambda" {
                return self.err(format!("`{}` takes {} arguments, got {n}", d.name, d.params.len()));
            }
            self.stack.truncate(nf + d.params.len());
        }
        self.stack.resize(nf + d.slots.max(d.params.len()), V::Nil);
        for i in n..d.params.len() {
            let Some(e) = &d.params[i].1 else { return self.err(format!("`{}` needs `{}`", d.name, d.params[i].0)) };
            let v = self.eval(e, nf)?;
            self.stack[nf + i] = v;
        }
        for (c, v) in d.captures.iter().zip(caught) {
            self.stack[nf + c.1] = v.clone()
        }
        for (i, t) in d.param_types.iter().enumerate() {
            if let Some(t) = t {
                if let Err(mut e) = t.check(&self.stack[nf + i], &d.params[i].0) {
                    self.stack.truncate(nf);
                    e.msg = format!("in `{}`, {}", d.name, e.msg);
                    return Err(e);
                }
            }
        }
        if !d.memo {
            return self.exec_fn(d, nf);
        }
        let k = (Rc::as_ptr(d) as usize, self.stack[nf..nf + d.params.len()].iter().map(V::key).collect::<Vec<_>>());
        if let Some(v) = self.memo.get(&k) {
            let v = v.clone();
            self.stack.truncate(nf);
            return Ok(v);
        }
        let v = self.exec_fn(d, nf)?;
        self.memo_cost += cost(&v);
        while self.memo_cost > MEMO_LIMIT {
            let Some(old) = self.memo_order.pop_front() else { break };
            if let Some(v) = self.memo.remove(&old) {
                self.memo_cost -= cost(&v)
            }
        }
        self.memo_order.push_back(k.clone());
        self.memo.insert(k, v.clone());
        Ok(v)
    }

    fn var(&mut self, n: &str) -> V {
        let h = &self.host;
        let v = match n {
            "pi" => return V::Num(std::f64::consts::PI),
            "tau" => return V::Num(std::f64::consts::TAU),
            "inf" => return V::Num(f64::INFINITY),
            "width" => return V::Num(h.size.0 as f64),
            "height" => return V::Num(h.size.1 as f64),
            "time" => V::Num(h.time),
            "dt" => V::Num(h.dt),
            "now" => V::Num(h.now),
            "frame" => V::Num(h.frame),
            "fps" => V::Num(h.fps),
            "key" => V::Str(h.key.clone()),
            _ => h.mouse_value(),
        };
        self.volatile();
        v
    }

    fn member(&mut self, o: &V, n: &Rc<str>, sw: Option<Swizzle>) -> R<V> {
        match o {
            V::Vec(..) | V::Quat(_) if sw.is_some() => {
                let s = sw.unwrap();
                ops::swizzle(o, s.n, s.ix).map_or_else(|| self.err(format!("{} has no `.{n}`", o.kind())), Ok)
            }
            V::Obj(x) => {
                if let Some(k) = x.class.fields.iter().position(|f| f == n) {
                    return Ok(x.fields.borrow()[k].clone());
                }
                if let Some(m) = x.class.methods.get().unwrap().iter().find(|m| m.name == *n) {
                    return Ok(V::Fn(Rc::new(Closure { def: m.clone(), caught: vec![], this: Some(x.clone()) })));
                }
                self.err(format!("{} has no `{n}`", x.class.name))
            }
            V::Map(m) => match (m.get_str(n), &**n) {
                (Some(v), _) => Ok(v),
                (None, "keys") => Ok(V::list(m.keys.borrow().clone())),
                (None, "values") => Ok(V::list(m.vals.borrow().clone())),
                (None, "len") => Ok(V::Num(m.keys.borrow().len() as f64)),
                _ => Ok(V::Nil),
            },
            V::List(l) if &**n == "len" => Ok(V::Num(l.data.borrow().len() as f64)),
            // a column: that field of every item
            V::List(l) if l.data.borrow().len() > 0 => {
                let items: Vec<V> = l.data.borrow().iter().collect();
                let mut out = Items::Any(vec![]);
                for x in &items {
                    out.push(self.member(x, n, sw)?)
                }
                Ok(V::List(Rc::new(List::new(out))))
            }
            V::Native(x) => match x.get(n) {
                Some(v) => Ok(v),
                None => self.err(format!("a {} has no `{n}`", x.kind())),
            },
            V::Nil => self.err(format!("cannot read `.{n}` of nil")),
            o => self.err(format!("{} has no `{n}`", o.kind())),
        }
    }
    fn method(&mut self, o: &V, n: &str, a: CallArgs) -> R<V> {
        if let V::Native(x) = o {
            if let Some(r) = x.call(n, &a) {
                return r;
            }
        }
        if let V::Map(m) = o {
            if let Some(f) = m.get_str(n) {
                return self.call(&f, a);
            }
        }
        if let V::Obj(x) = o {
            if let Some(k) = x.class.fields.iter().position(|f| &**f == n) {
                let f = x.fields.borrow()[k].clone();
                return self.call(&f, a);
            }
        }
        builtins::method(self, o, n, a)
    }

    // ------------------------------------------------------------ GPU statements

    fn draw(&mut self, d: &DrawSt, fp: usize, kind: DrawKind) -> R<()> {
        let fail = |e: String| Error::new(d.line, e);
        let mut named = Vec::with_capacity(d.named.len());
        for (n, e) in &d.named {
            named.push((n.clone(), self.eval(e, fp)?))
        }
        let what = self.eval(&d.what, fp)?;
        let mut with = Vec::with_capacity(d.with.len());
        for e in &d.with {
            with.push(self.eval(e, fp)?)
        }
        let to = match &d.to {
            Some(e) => Some(self.eval(e, fp)?),
            None => None,
        };
        if matches!(kind, DrawKind::Draw) && with.iter().any(|v| matches!(v, V::Fn(_))) {
            return self.render_functions(&what, &with, &named, to.as_ref(), fp).map_err(|e| at(e, d.line));
        }
        let Some(mut gpu) = self.gpu.take() else { return Ok(()) }; // headless: evaluate only
        let mut go = || -> R<()> {
            match kind {
                DrawKind::Draw => {
                    let names = names_of(&with).map_err(fail)?;
                    let program = self.program(&mut gpu, &names, false).map_err(fail)?;
                    let slots = self.slots(&mut gpu, program, &named, &d.scope, fp)?;
                    gpu.draw(Draw { program, what: &what, slots, opts: &named, to: to.as_ref() }, &self.host)
                        .map_err(fail)
                }
                DrawKind::Dispatch => {
                    let names = names_of(std::slice::from_ref(&what)).map_err(fail)?;
                    let program = self.program(&mut gpu, &names, true).map_err(fail)?;
                    let slots = self.slots(&mut gpu, program, &named, &d.scope, fp)?;
                    let n: Vec<f64> = match with.first() {
                        Some(V::Vec(n, c)) => c[..*n as usize].iter().map(|x| *x as f64).collect(),
                        Some(V::List(l)) => vec![l.data.borrow().len() as f64],
                        Some(v) => v.num().into_iter().collect(),
                        None => vec![1.0],
                    };
                    gpu.dispatch(program, slots, &n, &self.host).map_err(fail)
                }
                DrawKind::Run => {
                    let Some(c) = what.downcast::<Passes>() else {
                        return Err(fail(format!("`run` needs `passes ...`, got {}", what.kind())));
                    };
                    let mut progs = vec![];
                    for p in &c.list {
                        let mut v = vec![];
                        for n in &p.programs {
                            v.push(self.program(&mut gpu, n, false).map_err(fail)?)
                        }
                        progs.push(v)
                    }
                    let quad = V::str("screen");
                    for i in 0..progs.len() {
                        let to = gpu.enter_pass(c, &progs, i).map_err(fail)?;
                        for p in &progs[i] {
                            let slots = self.slots(&mut gpu, *p, &named, &d.scope, fp)?;
                            gpu.draw_pass(
                                Draw { program: *p, what: &quad, slots, opts: &named, to: None },
                                to.clone(),
                                &self.host,
                            )
                            .map_err(fail)?;
                        }
                    }
                    gpu.leave_passes(c);
                    Ok(())
                }
            }
        };
        let r = go();
        self.gpu = Some(gpu);
        r
    }
    fn program(&mut self, gpu: &mut Gpu, names: &[Rc<str>], compute: bool) -> Result<usize, String> {
        let n: Vec<&str> = names.iter().map(|n| &**n).collect();
        gpu.program(&n, compute, &|f| self.host.text(f), &self.prog.strings)
    }
    /// Look up everything a program wants: draw arguments first, then the script's variables.
    fn slots(
        &mut self,
        gpu: &mut Gpu,
        program: usize,
        named: &[(Rc<str>, V)],
        scope: &[(Name, usize)],
        fp: usize,
    ) -> R<Vec<V>> {
        let given = |n: &str| {
            named
                .iter()
                .find(|x| &*x.0 == n)
                .or_else(|| {
                    let c = canonical(n);
                    named.iter().find(|x| canonical(&x.0) == c)
                })
                .map(|x| x.1.clone())
        };
        let title = &gpu.programs[program].name;
        let ns = self.prog.shader_scopes.get(title.split(':').next().unwrap_or(title)).cloned().unwrap_or_default();
        let wants = gpu.programs[program].slots.clone();
        let mut out = Vec::with_capacity(wants.len());
        for s in wants.iter() {
            let v = if s.name.is_empty() {
                None
            } else if let Some(v) = given(&s.name) {
                Some(v)
            } else {
                match &s.places[0] {
                    Place::Attr { .. } => None,
                    Place::Texture { .. } if gpu.is_wired(&s.name) => None,
                    Place::Storage { writable: true, .. } => self.lookup(&ns, &s.name, scope, fp, true)?,
                    _ => {
                        let whole = match &s.parent {
                            Some(p) => given(p)
                                .or(self.lookup(&ns, p, scope, fp, false)?)
                                .and_then(|v| crate::gpu::field(&v, &s.name)),
                            None => None,
                        };
                        match whole {
                            Some(v) => Some(v),
                            None => self.lookup(&ns, &s.name, scope, fp, false)?,
                        }
                    }
                }
            };
            out.push(v.unwrap_or(V::Nil));
        }
        Ok(out)
    }
}

#[derive(Clone, Copy)]
pub enum DrawKind {
    Draw,
    Dispatch,
    Run,
}

fn names_of(v: &[V]) -> Result<Vec<Rc<str>>, String> {
    v.iter()
        .map(|v| {
            if let V::Str(s) = v {
                Ok(s.clone())
            } else {
                Err(format!("shaders are named by strings, got {}", v.kind()))
            }
        })
        .collect()
}

/// Attach a line to errors that do not have one yet.
fn at(mut e: Error, line: usize) -> Error {
    if e.line == 0 {
        e.line = line
    }
    e
}
