//! `gpu for`: compiles a script loop to a WGSL compute shader.
//!
//! The memory model depends on
//! what the body does to each list:
//! * it only touches its own element: plain writes; other elements it reads hold their values from before the loop;
//! * it reads and changes elements named by the list it loops over (`for a, b in edges`): iterations that share an
//!   element are put in different groups, which run one after another;
//! * it only adds to other elements (`+=`, `-=`): the sums are collected in fixed point and applied when the loop ends.
use crate::builtins::TABLE;
pub(crate) mod outputs;
pub(crate) mod render;
use crate::lang::{ast::*, Error, R};
use crate::value::*;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

/// Deferred sums count in steps of 2^-20, which leaves a range of +-2048.
const ONE: &str = "1048576.0";

/// A value the body takes from the script around it.
#[derive(Clone, PartialEq, Debug)]
pub enum Place {
    Previous,
    Global(usize),
    Derived(usize),
    Local(usize),
    Field(usize),
    Captured(usize, usize),
    Receiver(usize, usize),
    Var(Name),
    Member(Box<Place>, Name),
    Column(Box<Place>, Name),
}

/// `int`: every number in the list is whole, so it can be used as an index. For vectors, one bit per component.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum El {
    Num(bool),
    Vec(u8, u8),
    Mat(u8),
    /** a list of lists of numbers */
    Lists(bool),
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum T {
    I,
    F,
    B,
    V(u8),
    M(u8),
    L(El),
    Record(usize),
    Array(usize),
    Other,
}

/// Which element an index names: the iteration's own, column `n` of the list being looped over, or anything else.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
enum O {
    Own,
    Col(u8),
    Other,
}

#[derive(Default, Clone, PartialEq)]
struct Access {
    reads: BTreeSet<O>,
    adds: BTreeSet<O>,
    sets: BTreeSet<O>,
}
impl Access {
    fn writes(&self) -> impl Iterator<Item = &O> {
        self.adds.iter().chain(&self.sets)
    }
    fn written(&self) -> bool {
        self.writes().next().is_some()
    }
    fn summed(&self) -> bool {
        self.sets.is_empty()
            && self.adds.iter().any(|o| *o != O::Own)
            && (self.reads.is_empty() || self.adds.contains(&O::Other))
    }
    fn grouped(&self) -> bool {
        !self.summed() && self.writes().any(|o| matches!(o, O::Col(_)))
    }
}

pub struct Input {
    pub place: Place,
    pub ty: T,
    access: Access,
}
impl Input {
    pub fn snapshot(&self) -> bool {
        let a = &self.access;
        a.written() && !a.summed() && a.reads.iter().any(|o| *o == O::Other || (matches!(o, O::Col(_)) && !a.grouped()))
    }
    pub fn written(&self) -> bool {
        self.access.written()
    }
    /// Width of one element when its sums are deferred.
    pub fn summed(&self) -> Option<u8> {
        self.access.summed().then(|| match self.ty {
            T::L(El::Vec(n, _)) => n,
            _ => 1,
        })
    }
    /// The kernel can also run on a value of this type.
    pub fn fits(&self, v: T) -> bool {
        match (self.ty, v) {
            (T::L(El::Num(a)), T::L(El::Num(b))) | (T::L(El::Lists(a)), T::L(El::Lists(b))) => !a || b,
            (T::L(El::Vec(n, a)), T::L(El::Vec(m, b))) => n == m && a & b == a,
            (a, b) => a == b,
        }
    }
}
/// `near(list, point, radius)`: a spatial hash of `list`, rebuilt before each run.
pub struct Near {
    pub list: usize,
    pub radius: E,
    key: usize,
    pub dim: u8,
}

pub struct Kernel {
    pub inputs: Vec<Input>,
    pub nears: Vec<Near>,
    /// Columns of the looped-over list whose elements must not be shared within a group.
    pub columns: Vec<usize>,
    pub wgsl: String,
}

impl GpuLoop {
    fn own_slots(&self) -> HashSet<usize> {
        let mut out: HashSet<usize> = self.vars.iter().copied().collect();
        fn walk(b: &[St], out: &mut HashSet<usize>) {
            for s in b {
                match &s.s {
                    S::Let(k, _) => {
                        out.insert(*k);
                    }
                    S::LetMany(k, _) => out.extend(k),
                    S::For(k, _, b) => {
                        out.extend(k);
                        walk(b, out)
                    }
                    S::If(a, b) => {
                        for x in a {
                            walk(&x.1, out)
                        }
                        walk(b, out)
                    }
                    S::While(_, b) => walk(b, out),
                    _ => {}
                }
            }
        }
        walk(&self.body, &mut out);
        out
    }
}

struct X {
    s: String,
    t: T,
    o: O,
}
fn x(s: impl Into<String>, t: T) -> X {
    X { s: s.into(), t, o: O::Other }
}
#[derive(Clone, Copy)]
struct Slot {
    t: T,
    o: O,
}
type Get<'a> = &'a mut dyn FnMut(&Place) -> R<(V, T)>;

struct Gen<'a> {
    get: Get<'a>,
    textures: Option<Vec<outputs::Read>>,
    output: Option<outputs::Layout>,
    stage: Option<usize>,
    captures: HashMap<(usize, usize), usize>,
    inputs: Vec<Input>,
    /// The same list's accesses as of the last pass; decides how this pass spells them.
    seen: Vec<Access>,
    nears: Vec<Near>,
    /// Types and origins of locals, by function instance and slot. These only ever widen, so passes converge.
    slots: HashMap<(usize, usize), Slot>,
    annotations: HashMap<(usize, usize), Type>,
    records: Vec<Vec<(Name, T)>>,
    arrays: Vec<(T, usize)>,
    fills: BTreeSet<usize>,
    fragment: bool,
    frag_coord: bool,
    expected: Option<Type>,
    rets: HashMap<usize, T>,
    insts: Vec<String>,
    fns: Vec<Option<String>>,
    inst: usize,
    own: HashSet<usize>,
    known: HashSet<(usize, usize)>,
    ragged: BTreeSet<usize>,
    changed: bool,
    tmp: usize,
    depth: usize,
}

fn generator(get: Get, own: HashSet<usize>) -> Gen {
    Gen {
        textures: None,
        output: None,
        stage: None,
        captures: HashMap::new(),
        get,
        inputs: vec![],
        seen: vec![],
        nears: vec![],
        slots: HashMap::new(),
        annotations: HashMap::new(),
        records: vec![],
        arrays: vec![],
        fills: Default::default(),
        fragment: false,
        frag_coord: false,
        expected: None,
        rets: HashMap::new(),
        insts: vec!["main".into()],
        fns: vec![None],
        inst: 0,
        own,
        known: HashSet::new(),
        ragged: BTreeSet::new(),
        changed: true,
        tmp: 0,
        depth: 0,
    }
}

/// `over` is the type of the list looped over, or `None` for a range.
pub fn compile(l: &GpuLoop, over: Option<T>, get: Get) -> R<Kernel> {
    let mut g = generator(get, l.own_slots());
    for round in 0.. {
        if round == 40 {
            return Err(Error::new(l.line, "could not work out the types in this loop"));
        }
        g.changed = false;
        g.tmp = 0;
        g.known.clear();
        g.fns.iter_mut().for_each(|f| *f = None);
        for i in &mut g.inputs {
            i.access = Access::default()
        }
        let mut body = String::new();
        g.header(l, over, &mut body)?;
        g.block(&l.body, &mut body)?;
        for (k, i) in g.inputs.iter_mut().enumerate() {
            if i.access.written() {
                i.ty = match i.ty {
                    T::L(El::Num(true)) => {
                        g.changed = true;
                        T::L(El::Num(false))
                    }
                    T::L(El::Vec(n, m)) if m != 0 => {
                        g.changed = true;
                        T::L(El::Vec(n, 0))
                    }
                    t => t,
                }
            }
            if g.seen[k] != i.access {
                g.seen[k] = i.access.clone();
                g.changed = true
            }
        }
        if !g.changed {
            return g.finish(l, over, body);
        }
    }
    unreachable!()
}

fn wgsl(t: T) -> String {
    match t {
        T::Array(i) => return format!("Array{i}"),
        T::Record(i) => return format!("Record{i}"),
        T::I => "i32",
        T::F | T::Other => "f32",
        T::B => "bool",
        T::V(2) => "vec2f",
        T::V(3) => "vec3f",
        T::V(_) => "vec4f",
        T::M(3) => "mat3x3f",
        T::M(_) => "mat4x4f",
        T::L(e) => match e {
            El::Num(_) | El::Lists(_) => "f32",
            El::Vec(n, _) => return wgsl(T::V(n)),
            El::Mat(n) => return wgsl(T::M(n)),
        },
    }
    .into()
}
fn show(t: T) -> &'static str {
    match t {
        T::I | T::F => "a number",
        T::B => "a boolean",
        T::V(2) => "a vec2",
        T::V(3) => "a vec3",
        T::V(_) => "a vec4",
        T::M(_) => "a matrix",
        T::L(_) => "a list",
        T::Record(_) => "a record",
        T::Array(_) => "an array",
        T::Other => "this",
    }
}
fn wide(a: T, b: T) -> Option<T> {
    match (a, b) {
        (a, b) if a == b => Some(a),
        (T::I | T::F | T::B, T::I | T::F | T::B) => Some(if a == T::F || b == T::F { T::F } else { T::I }),
        _ => None,
    }
}
fn float(n: f64) -> String {
    let f = n as f32;
    if f.is_infinite() || f.is_nan() {
        "3.4028235e38".into()
    } else {
        format!("{f:?}f")
    }
}
fn err<X>(m: impl Into<String>) -> R<X> {
    Err(Error::new(0, m))
}
fn bad<X>(t: T, want: &str) -> R<X> {
    err(format!("expected {want}, got {}", show(t)))
}
const XYZW: [&str; 4] = ["x", "y", "z", "w"];

impl X {
    /// Convert to a type the value is known to widen to.
    fn to(&self, t: T) -> R<String> {
        Ok(match (self.t, t) {
            (a, b) if a == b => self.s.clone(),
            (T::I, T::F) => {
                if self.s.bytes().all(|c| c.is_ascii_digit()) {
                    format!("{}.0", self.s)
                } else {
                    format!("f32({})", self.s)
                }
            }
            (T::B, T::F) => format!("select(0.0, 1.0, {})", self.s),
            (T::B, T::I) => format!("select(0, 1, {})", self.s),
            (T::F, T::I) => format!("i32({})", self.s),
            (T::I | T::F, T::B) => format!("({} != {})", self.s, if self.t == T::I { "0" } else { "0.0" }),
            (T::V(n), T::B) => format!("any({} != {}())", self.s, wgsl(T::V(n))),
            (T::I | T::F | T::B, T::V(_)) => format!("{}({})", wgsl(t), self.to(T::F)?),
            _ => return bad(self.t, show(t)),
        })
    }
}

impl Gen<'_> {
    fn record(&mut self, fields: Vec<(Name, X)>) -> R<X> {
        if fields.is_empty() {
            return err("a GPU record needs at least one field");
        }
        let shape = fields.iter().map(|(name, v)| (name.clone(), v.t)).collect::<Vec<_>>();
        let id = self.records.iter().position(|s| s == &shape).unwrap_or_else(|| {
            self.records.push(shape);
            self.records.len() - 1
        });
        let args = fields.into_iter().map(|(_, v)| v.s).collect::<Vec<_>>();
        Ok(x(format!("Record{id}({})", args.join(",")), T::Record(id)))
    }

    fn array(&mut self, items: Vec<X>) -> R<X> {
        let Some(first) = items.first() else { return err("a local GPU array cannot be empty") };
        let mut element = first.t;
        for item in &items {
            if item.t != element {
                if matches!((item.t, element), (T::F, T::I) | (T::I, T::F)) {
                    element = T::F;
                } else {
                    return err("a local GPU array must have one element type");
                }
            }
        }
        let id = self.array_id(element, items.len());
        let args = items.iter().map(|v| v.to(element)).collect::<R<Vec<_>>>()?;
        Ok(x(format!("Array{id}({})", args.join(",")), T::Array(id)))
    }

    fn array_id(&mut self, element: T, len: usize) -> usize {
        let shape = (element, len);
        self.arrays.iter().position(|s| *s == shape).unwrap_or_else(|| {
            self.arrays.push(shape);
            self.arrays.len() - 1
        })
    }

    /// Evaluate typed literals with context so that, for example, an integer
    /// field in a struct constructor doesn't first widen to f32.
    fn expr_as(&mut self, e: &E, ty: &Type) -> R<X> {
        match (e, ty) {
            (E::Map(items), Type::Record(name, fields)) => {
                if items.len() != fields.len() {
                    return err(format!("expected {} fields for `{name}`, got {}", fields.len(), items.len()));
                }
                let mut values = vec![];
                for (key, field_ty) in fields {
                    let Some((_, val)) = items.iter().find(|(k, _)| matches!(k, E::Lit(V::Str(n)) if n == key)) else {
                        return err(format!("missing field `{name}.{key}`"));
                    };
                    let v = self.expr_as(val, field_ty).map_err(|mut e| {
                        e.msg = format!("`{name}.{key}`: {}", e.msg);
                        e
                    })?;
                    values.push((key.clone(), v));
                }
                self.record(values)
            }
            (E::List(items), Type::Array(item, size)) => {
                if let Some(n) = size {
                    if items.len() != *n {
                        return err(format!("expected {n} elements, got {}", items.len()));
                    }
                }
                let values = items.iter().map(|e| self.expr_as(e, item)).collect::<R<_>>()?;
                self.array(values)
            }
            _ => {
                let v = self.expr(e)?;
                self.annotate(v, ty)
            }
        }
    }

    fn annotate(&self, v: X, ty: &Type) -> R<X> {
        match ty {
            Type::Named(name) => {
                let t = match &**name {
                    "float" => T::F,
                    "int" => T::I,
                    "bool" => T::B,
                    "vec2" => T::V(2),
                    "vec3" => T::V(3),
                    "vec4" => T::V(4),
                    "mat3" => T::M(3),
                    "mat4" => T::M(4),
                    _ => return err(format!("type `{name}` is not supported on the GPU")),
                };
                if t == v.t {
                    return Ok(v);
                }
                if t == T::F && v.t == T::I {
                    return Ok(X { s: v.to(t)?, t, o: v.o });
                }
                err(format!("expected `{name}`, got {}", show(v.t)))
            }
            Type::Record(name, fields) => {
                let T::Record(id) = v.t else { return err(format!("expected `{name}`, got {}", show(v.t))) };
                let shape = &self.records[id];
                if shape.len() != fields.len() {
                    return err(format!("expected {} fields for `{name}`, got {}", fields.len(), shape.len()));
                }
                for ((n, t), (key, ty)) in shape.iter().zip(fields) {
                    if n != key || self.annotate(x("", *t), ty).map_or(true, |value| value.t != *t) {
                        return err(format!("incompatible field `{name}.{key}`"));
                    }
                }
                Ok(v)
            }
            Type::Array(item, size) => {
                let T::Array(id) = v.t else { return bad(v.t, "a fixed-size array") };
                let (elem, len) = self.arrays[id];
                if let Some(n) = size {
                    if *n != len {
                        return err(format!("expected {n} elements, got {len}"));
                    }
                }
                if self.annotate(x("", elem), item)?.t != elem {
                    return err("array element type does not match its annotation");
                }
                Ok(v)
            }
        }
    }

    fn record_types(&self) -> String {
        let mut result = String::new();
        for (id, (item, n)) in self.arrays.iter().enumerate() {
            result += &format!("alias Array{id} = array<{}, {n}>;\n", wgsl(*item));
        }
        for (id, fields) in self.records.iter().enumerate() {
            result += &format!("struct Record{id} {{");
            for (i, (_, ty)) in fields.iter().enumerate() {
                result += &format!("field{i}: {},", wgsl(*ty));
            }
            result += "}\n";
        }
        for &id in &self.fills {
            let (element, n) = self.arrays[id];
            result += &format!(
                "fn fill{id}(value:{}) -> Array{id} {{
var data:Array{id};
for(var i=0; i<{n}; i++) {{data[i]=value;}}
return data;
}}
",
                wgsl(element)
            );
        }
        result
    }

    fn place(&self, e: &E) -> Option<Place> {
        Some(match e {
            E::Global(g) => Place::Global(*g),
            E::Derived(g) => Place::Derived(*g),
            E::Field(k) if self.inst == 0 => Place::Field(*k),
            E::Field(k) => Place::Receiver(self.stage?, *k),
            E::Local(k) if self.inst != 0 => Place::Captured(self.stage?, *self.captures.get(&(self.inst, *k))?),
            E::Var(n) if !matches!(&**n, "fragCoord" | "pi" | "tau") => Place::Var(n.clone()),
            E::Local(k) if self.inst == 0 && !self.own.contains(k) => Place::Local(*k),
            E::Member(o, n, _) => Place::Member(Box::new(self.place(o)?), n.clone()),
            _ => return None,
        })
    }
    fn input(&mut self, p: Place) -> R<usize> {
        if let Some(i) = self.inputs.iter().position(|i| i.place == p) {
            return Ok(i);
        }
        let (v, ty) = (self.get)(&p)?;
        // A previous kernel may have written fractional values to an initially integral list.
        // Only the CPU-side iteration domain is eligible for integer specialization.
        let ty = if matches!(ty, T::L(El::Num(true))) { T::L(El::Num(false)) } else { ty };
        if ty == T::Other {
            return err(format!("{} cannot be used inside `gpu for`", v.kind()));
        }
        self.inputs.push(Input { place: p, ty, access: Access::default() });
        self.seen.push(Access::default());
        self.changed = true;
        Ok(self.inputs.len() - 1)
    }
    fn fresh(&mut self) -> usize {
        self.tmp += 1;
        self.tmp
    }

    /// Declare a local: the widest type seen for it wins.
    fn declare(&mut self, k: usize, v: &X) -> R<T> {
        self.known.insert((self.inst, k));
        let t = if v.t == T::Other { T::F } else { v.t };
        let s = self.slots.entry((self.inst, k)).or_insert_with(|| {
            self.changed = true;
            Slot { t, o: v.o }
        });
        let w = wide(s.t, t)
            .ok_or_else(|| Error::new(0, format!("a variable cannot hold {} and later {}", show(s.t), show(t))))?;
        if w != s.t {
            s.t = w;
            self.changed = true
        }
        if s.o != v.o && s.o != O::Other {
            s.o = O::Other;
            self.changed = true
        }
        Ok(s.t)
    }
    fn set_local(&mut self, k: usize, v: &X, out: &mut String) -> R<()> {
        let t = self.declare(k, v)?;
        *out += &format!("var l{k}: {} = {};\n", wgsl(t), v.to(t)?);
        Ok(())
    }

    /// Bind the loop variables to iteration `i`.
    fn header(&mut self, l: &GpuLoop, over: Option<T>, out: &mut String) -> R<()> {
        let own = X { s: "i".into(), t: T::I, o: O::Own };
        match over {
            None => self.set_local(l.vars[0], &own, out),
            Some(T::L(el)) => self.bind(&l.vars, &own, "over[i]", el, true, out),
            Some(T::Other) => {
                let Some(v) = self.record_list(&l.over, "i", O::Own)? else {
                    return err("expected a named list of GPU records");
                };
                self.bind_value(&l.vars, &own, &v, out)
            }
            Some(t) => bad(t, "a list or range to loop over"),
        }
    }
    fn bind_value(&mut self, vars: &[usize], i: &X, value: &X, out: &mut String) -> R<()> {
        match vars {
            [k] => self.set_local(*k, value, out),
            [index, k] => {
                self.set_local(*index, i, out)?;
                self.set_local(*k, value, out)
            }
            _ => err("expected a value or an index and a value"),
        }
    }
    /// `for x`, `for i, x` or `for a, b, c`: the same rules as an ordinary loop.
    fn bind(&mut self, vars: &[usize], i: &X, item: &str, el: El, main: bool, out: &mut String) -> R<()> {
        let col = |k: usize| if main { O::Col(k as u8) } else { O::Other };
        let part = |k: usize, m: u8| {
            let s = format!("{item}.{}", XYZW[k]);
            if m >> k & 1 == 1 {
                X { s: format!("i32({s})"), t: T::I, o: col(k) }
            } else {
                x(s, T::F)
            }
        };
        let rest = match (vars.len(), el) {
            (1, _) => 0,
            (2, _) => {
                self.set_local(vars[0], i, out)?;
                1
            }
            (n, El::Vec(w, _)) if n == w as usize + 1 => {
                self.set_local(vars[0], i, out)?;
                1
            }
            _ => 0,
        };
        match (&vars[rest..], el) {
            ([v], El::Num(int)) => self.set_local(
                *v,
                &if int { X { s: format!("i32({item})"), t: T::I, o: col(0) } } else { x(item, T::F) },
                out,
            ),
            ([v], El::Vec(n, _)) => self.set_local(*v, &x(item, T::V(n)), out),
            ([v], El::Mat(n)) => self.set_local(*v, &x(item, T::M(n)), out),
            (vs, El::Vec(n, m)) if vs.len() <= n as usize => {
                for (k, v) in vs.iter().enumerate() {
                    self.set_local(*v, &part(k, m), out)?
                }
                Ok(())
            }
            _ => err("the loop variables do not match the items of the list"),
        }
    }

    // ------------------------------------------------------------ statements

    fn block(&mut self, b: &[St], out: &mut String) -> R<()> {
        for s in b {
            self.stmt(&s.s, out).map_err(|mut e| {
                if e.line == 0 {
                    e.line = s.line
                }
                e
            })?
        }
        Ok(())
    }
    fn stmt(&mut self, s: &S, out: &mut String) -> R<()> {
        match s {
            S::Expr(e) => {
                let v = self.expr(e)?;
                if v.s.ends_with(')') && v.s.starts_with("f_") {
                    *out += &format!("{};\n", v.s)
                }
            }
            S::Let(k, e) => {
                if let E::Typed(_, ty) = e {
                    self.annotations.insert((self.inst, *k), ty.clone());
                }
                let v = self.expr(e)?;
                self.set_local(*k, &v, out)?
            }
            S::LetMany(ks, e) => {
                let v = self.expr(e)?;
                let T::V(n) = v.t else { return bad(v.t, "a vector to unpack") };
                if ks.len() > n as usize {
                    return err(format!("expected {} values, got {n}", ks.len()));
                }
                let t = self.fresh();
                *out += &format!("let t{t} = {};\n", v.s);
                for (i, k) in ks.iter().enumerate() {
                    self.set_local(*k, &x(format!("t{t}.{}", XYZW[i]), T::F), out)?
                }
            }
            S::Assign(l, op, r) => self.assign(l, *op, r, out)?,
            S::If(arms, other) => {
                for (i, (c, b)) in arms.iter().enumerate() {
                    let c = self.expr(c)?.to(T::B)?;
                    if i > 0 {
                        *out += "else {\n"
                    }
                    *out += &format!("if ({c}) {{\n");
                    self.block(b, out)?;
                    *out += "}\n";
                }
                if !other.is_empty() {
                    *out += "else {\n";
                    self.block(other, out)?;
                    *out += "}\n"
                }
                for _ in 1..arms.len() {
                    *out += "}\n"
                }
            }
            S::While(c, b) => {
                let c = self.expr(c)?.to(T::B)?;
                *out += &format!("while ({c}) {{\n");
                self.block(b, out)?;
                *out += "}\n"
            }
            S::For(vars, it, b) => self.repeat(vars, it, b, out)?,
            S::Return(e) => match e {
                Some(e) if self.inst > 0 => {
                    let v = match self.expected.clone() {
                        Some(Type::Named(n)) if &*n == "void" => return err("a void function cannot return a value"),
                        Some(ty) => self.expr_as(e, &ty)?,
                        None => self.expr(e)?,
                    };
                    let old = self.rets.get(&self.inst).copied();
                    let t = match old {
                        None | Some(T::Other) => v.t,
                        Some(o) => wide(o, v.t).ok_or_else(|| {
                            Error::new(0, format!("this function returns both {} and {}", show(o), show(v.t)))
                        })?,
                    };
                    if old != Some(t) {
                        self.rets.insert(self.inst, t);
                        self.changed = true
                    }
                    *out += &format!("return {};\n", v.to(t)?);
                }
                None if self.expected.as_ref().is_some_and(|ty| !matches!(ty, Type::Named(n) if &**n == "void")) => {
                    return err("a typed function must return a value")
                }
                _ => *out += "return;\n",
            },
            S::Break => *out += "break;\n",
            S::Continue => *out += "continue;\n",
            S::Draw(_) | S::Dispatch(_) | S::Run(_) | S::Gpu(_) => {
                return err("`gpu for` bodies compute; they cannot draw or start other GPU work")
            }
            S::Derive(..) => return err("`:=` does not work inside `gpu for`"),
        }
        Ok(())
    }

    fn repeat(&mut self, vars: &[usize], it: &E, b: &[St], out: &mut String) -> R<()> {
        let n = self.fresh();
        let count = |out: &mut String, a: String, b: X, cmp: &str| -> R<()> {
            *out += &format!(
                "for (var n{n} = {a}; {} {cmp} {}; n{n}++) {{\n",
                if b.t == T::F { format!("f32(n{n})") } else { format!("n{n}") },
                b.s
            );
            Ok(())
        };
        let me = x(format!("n{n}"), T::I);
        match it {
            E::Range(a, z, inc) => {
                let (a, z) = (self.expr(a)?.to(T::I)?, self.expr(z)?);
                count(out, a, z, if *inc { "<=" } else { "<" })?;
                self.set_local(vars[0], &me, out)?
            }
            // for j in near(points, at, radius)
            E::Call(f, a, _) if matches!(&**f, E::Lit(V::Builtin(k)) if TABLE[*k as usize].name == "near") => {
                let [list, at, radius] = &a.pos[..] else {
                    return err("`near` takes a list of points, a point and a radius");
                };
                let list = match self.place(list) {
                    Some(p) => self.input(p)?,
                    None => return err("`near` searches a list that exists before the loop"),
                };
                let T::L(El::Vec(dim @ (2 | 3), _)) = self.inputs[list].ty else {
                    return bad(self.inputs[list].ty, "a list of points");
                };
                if !self.constant(radius) {
                    return err("the radius given to `near` must be the same for every iteration");
                }
                let r = self.expr(radius)?.to(T::F)?;
                let p = self.expr(at)?.to(T::V(dim))?;
                let g = match self.nears.iter().position(|n| n.list == list && n.key == radius as *const E as usize) {
                    Some(g) => g,
                    None => {
                        self.nears.push(Near { list, radius: radius.clone(), key: radius as *const E as usize, dim });
                        self.nears.len() - 1
                    }
                };
                // Some spatial-hash solvers apply a contribution for each visited bucket.
                // The default instead visits each point once, even when cell hashes collide.
                let buckets = match a.named.as_slice() {
                    [] => false,
                    [(name, E::Lit(V::Bool(b)))] if &**name == "buckets" => *b,
                    _ => return err("near accepts only a literal boolean for the optional buckets argument"),
                };
                let from = self.element(list, O::Other, &format!("j{n}"), true);
                let (v, cells) = (format!("vec{dim}i"), if dim == 3 { 27 } else { 9 });
                let reject =
                    if buckets { String::new() } else { format!(" || any({v}(floor(q{n} * (1.0 / r{n}))) != o{n})") };
                let off = if dim == 3 {
                    format!("vec3i(k{n} % 3, k{n} / 3 % 3, k{n} / 9)")
                } else {
                    format!("vec2i(k{n} % 3, k{n} / 3)")
                };
                *out += &format!("{{\nlet p{n} = {p}; let r{n} = {r}; let c{n} = {v}(floor(p{n} * (1.0 / r{n})));\nvar k{n} = 0; var e{n} = 0; var o{n} = {v}();\nloop {{\n\
                    while (e{n} == 0 && k{n} < {cells}) {{ o{n} = c{n} + {off} - 1; k{n}++; e{n} = head{g}[cell{dim}(o{n}, arrayLength(&head{g}))]; }}\nif (e{n} == 0) {{ break; }}\n\
                    let j{n} = e{n} - 1; e{n} = next{g}[j{n}];\nlet q{n} = {from};\nlet d{n} = q{n} - p{n};\n\
                    if (dot(d{n}, d{n}) > r{n} * r{n}{reject}) {{ continue; }}\n");
                self.set_local(vars[0], &x(format!("j{n}"), T::I), out)?;
                self.block(b, out)?;
                *out += "}\n}\n";
                return Ok(());
            }
            // for j in lists[i]
            E::Index(l, i) if matches!(self.list(l)?, Some((_, El::Lists(_)))) => {
                let Some((k, El::Lists(int))) = self.list(l)? else { unreachable!() };
                let i = self.expr(i)?.to(T::I)?;
                self.ragged.insert(k);
                self.inputs[k].access.reads.insert(O::Other);
                *out += &format!("let s{n} = {i};\n");
                count(out, format!("i32(L{k}[s{n}])"), x(format!("i32(L{k}[s{n} + 1])"), T::I), "<")?;
                let at = x(format!("n{n} - i32(L{k}[s{n}])"), T::I);
                self.bind(vars, &at, &format!("L{k}[n{n}]"), El::Num(int), false, out)?;
            }
            e => {
                if let Some(v) = self.record_list(e, &me.s, O::Other)? {
                    let p = self.place(e).unwrap();
                    let len = self.uniform(Place::Member(Box::new(p), "len".into()))?;
                    count(out, "0".into(), len, "<")?;
                    self.bind_value(vars, &me, &v, out)?;
                } else {
                    match self.list(e)? {
                        Some((k, el)) => {
                            let len = self.length(k)?;
                            count(out, "0".into(), len, "<")?;
                            let item = self.element(k, O::Other, &format!("n{n}"), false);
                            self.bind(vars, &me, &item, el, false, out)?;
                        }
                        None => {
                            let z = self.expr(e)?;
                            if let T::Array(id) = z.t {
                                let (t, len) = self.arrays[id];
                                *out += &format!("let items{n} = {};\n", z.s);
                                count(out, "0".into(), x(len.to_string(), T::I), "<")?;
                                self.bind_value(vars, &me, &x(format!("items{n}[n{n}]"), t), out)?;
                            } else {
                                if !matches!(z.t, T::I | T::F) {
                                    return bad(z.t, "something to loop over");
                                }
                                count(out, "0".into(), z, "<")?;
                                self.set_local(vars[0], &me, out)?
                            }
                        }
                    }
                }
            }
        }
        self.block(b, out)?;
        *out += "}\n";
        Ok(())
    }
    fn constant(&self, e: &E) -> bool {
        match e {
            E::Lit(_) => true,
            E::Bin(_, a, b) => self.constant(a) && self.constant(b),
            E::Neg(a) => self.constant(a),
            E::Call(f, a, _) => matches!(**f, E::Lit(_)) && a.pos.iter().all(|e| self.constant(e)),
            e => self.place(e).is_some(),
        }
    }

    /// Only WGSL locals are mutable by value. Storage writes still go through
    /// the parallel-access checks below, including writes to individual lanes.
    fn local_part(&mut self, e: &E) -> R<Option<X>> {
        match e {
            E::Local(k) if self.known.contains(&(self.inst, *k)) => Ok(Some(self.expr(e)?)),
            E::Index(base, index) => {
                let Some(base) = self.local_part(base)? else { return Ok(None) };
                let T::Array(id) = base.t else { return Ok(None) };
                let idx = self.expr(index)?.to(T::I)?;
                Ok(Some(x(format!("{}[{idx}]", base.s), self.arrays[id].0)))
            }
            E::Member(base, n, _) => {
                let Some(base) = self.local_part(base)? else { return Ok(None) };
                let T::Record(id) = base.t else { return Ok(None) };
                let Some((i, (_, t))) = self.records[id].iter().enumerate().find(|(_, (k, _))| k == n) else {
                    return err(format!("record has no field `{n}`"));
                };
                Ok(Some(x(format!("{}.field{i}", base.s), *t)))
            }
            _ => Ok(None),
        }
    }

    fn assign(&mut self, l: &E, op: Option<Op>, r: &E, out: &mut String) -> R<()> {
        let v = self.expr(r)?;
        if matches!(l, E::Index(..) | E::Member(..)) {
            if let Some(part) = self.local_part(l)? {
                let v = match op {
                    Some(op) => self.bin(op, x(part.s.clone(), part.t), v)?,
                    None => v,
                };
                if part.t != v.t && (part.t, v.t) != (T::F, T::I) {
                    return bad(v.t, show(part.t));
                }
                *out += &format!("{} = {};\n", part.s, v.to(part.t)?);
                return Ok(());
            }
        }
        // component of something: `v[i].y += ...`
        let (target, sw) = match l {
            E::Member(o, _, Some(sw)) if self.place(l).is_none() => (&**o, Some(*sw)),
            l => (l, None),
        };
        let (lhs, t) = match target {
            E::Local(k) if self.known.contains(&(self.inst, *k)) => {
                let s = self.slots[&(self.inst, *k)];
                if sw.is_none() {
                    let cur = x(format!("l{k}"), s.t);
                    let new = match op {
                        Some(op) => self.bin(op, cur, v)?,
                        None => x(v.s, v.t),
                    };
                    let new = match self.annotations.get(&(self.inst, *k)) {
                        Some(ty) => self.annotate(new, ty)?,
                        None => new,
                    };
                    let t = self.declare(*k, &new)?;
                    *out += &format!("l{k} = {};\n", new.to(t)?);
                    return Ok(());
                }
                (format!("l{k}"), s.t)
            }
            E::Index(o, i) => {
                let Some((k, el)) = self.list(o)? else {
                    return err("only list elements and the loop's own variables can be changed inside `gpu for`");
                };
                let i = self.expr(i)?;
                let idx = i.to(T::I)?;
                let t = match el {
                    El::Num(_) => T::F,
                    El::Vec(n, _) => T::V(n),
                    El::Mat(n) => T::M(n),
                    El::Lists(_) => return err("lists of lists cannot be changed inside `gpu for`"),
                };
                if let (Some(sign), None, false) = (
                    match op {
                        Some(Op::Add) => Some(""),
                        Some(Op::Sub) => Some("-"),
                        _ => None,
                    },
                    sw,
                    matches!(t, T::M(_)),
                ) {
                    self.inputs[k].access.adds.insert(i.o);
                    if self.seen[k].summed() {
                        let n = self.fresh();
                        let w = if let T::V(w) = t { w as usize } else { 1 };
                        *out += &format!("{{ let a{n} = {idx} * {w}; let d{n} = {sign}({}) * {ONE};\n", v.to(t)?);
                        for c in 0..w {
                            *out += &format!(
                                "atomicAdd(&sum{k}[a{n} + {c}], i32(clamp(d{n}{}, -2.14e9, 2.14e9)));\n",
                                if w > 1 { format!(".{}", XYZW[c]) } else { String::new() }
                            )
                        }
                        *out += "}\n";
                        return Ok(());
                    }
                } else {
                    self.inputs[k].access.sets.insert(i.o);
                }
                if i.o == O::Other && self.seen[k].written() && !self.seen[k].summed() {
                    return err("several iterations may write this element at once; only `+=` and `-=` work on elements other than the iteration's own");
                }
                (format!("L{k}[{idx}]"), t)
            }
            _ => return err("a `gpu for` can change list elements and its own variables; keep results in a list"),
        };
        match sw {
            None => {
                let new = match op {
                    Some(op) => self.bin(op, x(lhs.clone(), t), v)?,
                    None => v,
                };
                *out += &format!("{lhs} = {};\n", new.to(t)?)
            }
            Some(sw) => {
                let n = self.fresh();
                let part = |k: u8| XYZW[k as usize];
                let get: String = sw.ix[..sw.n as usize].iter().map(|k| part(*k)).collect();
                let new = match op {
                    Some(op) => {
                        self.bin(op, x(format!("{lhs}.{get}"), if sw.n == 1 { T::F } else { T::V(sw.n) }), v)?
                    }
                    None => v,
                };
                if sw.n == 1 {
                    *out += &format!("{lhs}.{get} = {};\n", new.to(T::F)?)
                } else {
                    *out += &format!("let t{n} = {};\n", new.to(T::V(sw.n))?);
                    for c in 0..sw.n as usize {
                        *out += &format!("{lhs}.{} = t{n}.{};\n", part(sw.ix[c]), XYZW[c])
                    }
                }
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------ lists

    /// The input list an expression names, if it does.
    fn list(&mut self, e: &E) -> R<Option<(usize, El)>> {
        let Some(p) = self.place(e) else { return Ok(None) };
        let i = self.input(p)?;
        Ok(if let T::L(el) = self.inputs[i].ty { Some((i, el)) } else { None })
    }
    fn length(&mut self, k: usize) -> R<X> {
        let p = Place::Member(Box::new(self.inputs[k].place.clone()), "len".into());
        let i = self.input(p)?;
        self.inputs[i].access.reads.insert(O::Other);
        Ok(x(format!("i32(U.u{i})"), T::I))
    }
    /// Read an element. Elements that this loop changes elsewhere are read as they were before it.
    fn element(&mut self, k: usize, o: O, i: &str, _near: bool) -> String {
        self.inputs[k].access.reads.insert(o);
        let a = &self.seen[k];
        let live = !a.written() || a.summed() || o == O::Own || (a.grouped() && matches!(o, O::Col(_)));
        format!("{}{k}[{i}]", if live { "L" } else { "old" })
    }

    // ------------------------------------------------------------ expressions

    /// Records have value semantics in shaders. Capture their leaves through
    /// the normal uniform / storage paths, rebuilding the record in WGSL.
    fn captured_record(&mut self, p: Place, value: &Map, index: Option<(&str, O)>, depth: usize) -> R<X> {
        if depth >= 16 {
            return err("GPU records cannot be cyclic or nested more than 16 levels");
        }
        let mut fields = vec![];
        for (name, value) in value.keys.borrow().iter().zip(value.vals.borrow().iter()) {
            let V::Str(name) = name else { return err("GPU record keys must be constant names") };
            let field = if index.is_some() {
                Place::Column(Box::new(p.clone()), name.clone())
            } else {
                Place::Member(Box::new(p.clone()), name.clone())
            };
            let v = if let V::Map(m) = value {
                self.captured_record(field, m, index, depth + 1)?
            } else if let Some((idx, o)) = index {
                let k = self.input(field)?;
                let s = self.element(k, o, idx, false);
                match self.inputs[k].ty {
                    T::L(El::Num(_)) if matches!(value, V::Bool(_)) => x(format!("({s} != 0.0)"), T::B),
                    T::L(El::Num(_)) => x(s, T::F),
                    T::L(El::Vec(n, _)) => x(s, T::V(n)),
                    T::L(El::Mat(n)) => x(s, T::M(n)),
                    _ => return err(format!("unsupported GPU array field `{name}`")),
                }
            } else {
                self.uniform(field)?
            };
            fields.push((name.clone(), v));
        }
        self.record(fields)
    }

    fn record_list(&mut self, e: &E, idx: &str, o: O) -> R<Option<X>> {
        let Some(p) = self.place(e) else { return Ok(None) };
        if self.inputs.iter().any(|i| i.place == p) {
            return Ok(None);
        }
        let (V::List(l), T::Other) = (self.get)(&p)? else { return Ok(None) };
        let Some(V::Map(m)) = l.data.borrow().iter().next() else { return Ok(None) };
        Ok(Some(self.captured_record(p, &m, Some((idx, o)), 0)?))
    }

    fn uniform(&mut self, p: Place) -> R<X> {
        let i = self.input(p)?;
        if let T::L(_) = self.inputs[i].ty {
            return err("a whole list cannot be used inside `gpu for`; pick an element with `[i]`");
        }
        self.inputs[i].access.reads.insert(O::Other);
        Ok(if self.inputs[i].ty == T::B {
            x(format!("(U.u{i} != 0.0)"), T::B)
        } else {
            x(format!("U.u{i}"), self.inputs[i].ty)
        })
    }

    fn expr(&mut self, e: &E) -> R<X> {
        if let Some(p) = self.place(e) {
            if !self.inputs.iter().any(|i| i.place == p) {
                match (self.get)(&p)?.0 {
                    V::Fn(_) | V::Class(_) => return err("functions can only be called inside `gpu for`"),
                    V::Map(m) => return self.captured_record(p, &m, None, 0),
                    _ => {}
                }
            }
            return self.uniform(p);
        }
        Ok(match e {
            E::Var(n) if &**n == "pi" => x(float(std::f64::consts::PI), T::F),
            E::Var(n) if &**n == "tau" => x(float(std::f64::consts::TAU), T::F),
            E::Var(n) if &**n == "fragCoord" => {
                if !self.fragment {
                    return err("fragCoord requires a fragment shader");
                }
                self.frag_coord = true;
                x("fragCoord", T::V(3))
            }
            E::Typed(e, ty) => self.expr_as(e, ty)?,
            E::List(items) => {
                let values = items.iter().map(|e| self.expr(e)).collect::<R<_>>()?;
                self.array(values)?
            }
            E::Lit(V::Num(n)) => {
                if n.fract() == 0.0 && n.abs() < 1e9 {
                    x(if *n < 0.0 { format!("({n})") } else { format!("{n}") }, T::I)
                } else {
                    x(if *n < 0.0 { format!("({})", float(*n)) } else { float(*n) }, T::F)
                }
            }
            E::Lit(V::Bool(b)) => x(b.to_string(), T::B),
            E::Lit(V::Vec(n, c)) => x(
                format!(
                    "{}({})",
                    wgsl(T::V(*n)),
                    c[..*n as usize].iter().map(|c| float(*c as f64)).collect::<Vec<_>>().join(", ")
                ),
                T::V(*n),
            ),
            E::Lit(v) => return err(format!("{} cannot be used inside `gpu for`", v.kind())),
            E::Local(k) => {
                let s = self
                    .slots
                    .get(&(self.inst, *k))
                    .copied()
                    .ok_or_else(|| Error::new(0, "this variable is not visible here"))?;
                X { s: format!("l{k}"), t: s.t, o: s.o }
            }
            E::Bin(Op::In, a, b) => {
                let a = self.expr(a)?;
                match &**b {
                    E::Range(l, h, inc) => {
                        let (l, h) = (self.expr(l)?.to(T::F)?, self.expr(h)?.to(T::F)?);
                        let a = a.to(T::F)?;
                        x(format!("({a} >= {l} && {a} {} {h})", if *inc { "<=" } else { "<" }), T::B)
                    }
                    E::Index(l, i) => match self.list(l)? {
                        Some((k, El::Lists(_))) => {
                            self.ragged.insert(k);
                            self.inputs[k].access.reads.insert(O::Other);
                            let i = self.expr(i)?.to(T::I)?;
                            x(format!("has{k}({i}, {})", a.to(T::F)?), T::B)
                        }
                        _ => return err("`in` needs a range or a list of lists inside `gpu for`"),
                    },
                    _ => return err("`in` needs a range or a list of lists inside `gpu for`"),
                }
            }
            E::Bin(op, a, b) => {
                let a = self.expr(a)?;
                if let (Op::Pow, E::Lit(V::Num(n @ (2.0 | 3.0)))) = (op, &**b) {
                    return Ok(x(format!("({})", vec![a.s.as_str(); *n as usize].join(" * ")), a.t));
                }
                let b = self.expr(b)?;
                self.bin(*op, a, b)?
            }
            E::And(a, b) => x(format!("({} && {})", self.expr(a)?.to(T::B)?, self.expr(b)?.to(T::B)?), T::B),
            E::Or(a, b) => x(format!("({} || {})", self.expr(a)?.to(T::B)?, self.expr(b)?.to(T::B)?), T::B),
            E::Not(a) => x(format!("!{}", self.expr(a)?.to(T::B)?), T::B),
            E::Neg(a) => {
                let a = self.expr(a)?;
                let t = if a.t == T::B { T::I } else { a.t };
                x(format!("(-{})", a.to(t)?), t)
            }
            E::If(c, a, b) => {
                let (c, a, b) = (self.expr(c)?.to(T::B)?, self.expr(a)?, self.expr(b)?);
                let t = wide(a.t, b.t).ok_or_else(|| {
                    Error::new(0, format!("the two sides of `if` are {} and {}", show(a.t), show(b.t)))
                })?;
                x(format!("select({}, {}, {c})", b.to(t)?, a.to(t)?), t)
            }
            E::Vector(v) => {
                let v = v.iter().map(|e| self.expr(e)).collect::<R<Vec<_>>>()?;
                self.vector(&v)?
            }
            E::Map(items) => {
                let mut values = vec![];
                for (key, val) in items {
                    let E::Lit(V::Str(name)) = key else { return err("GPU record keys must be constant names") };
                    if values.iter().any(|(k, _)| k == name) {
                        return err(format!("duplicate record field `{name}`"));
                    }
                    let v = self.expr(val)?;
                    let v = if v.t == T::I { x(v.to(T::F)?, T::F) } else { v };
                    values.push((name.clone(), v));
                }
                self.record(values)?
            }
            E::Member(o, n, sw) => {
                let o = self.expr(o)?;
                if let T::Array(id) = o.t {
                    if &**n == "len" {
                        return Ok(x(self.arrays[id].1.to_string(), T::I));
                    }
                }
                if let T::Record(id) = o.t {
                    let Some((i, (_, t))) = self.records[id].iter().enumerate().find(|(_, (k, _))| k == n) else {
                        return err(format!("record has no field `{n}`"));
                    };
                    return Ok(x(format!("{}.field{i}", o.s), *t));
                }
                match (o.t, sw) {
                    (T::V(n), Some(s)) if s.ix[..s.n as usize].iter().all(|i| *i < n) => x(
                        format!(
                            "{}.{}",
                            o.s,
                            s.ix[..s.n as usize].iter().map(|i| XYZW[*i as usize]).collect::<String>()
                        ),
                        if s.n == 1 { T::F } else { T::V(s.n) },
                    ),
                    _ => return err(format!("{} has no `{n}`", show(o.t))),
                }
            }
            E::Index(o, i) => {
                let i = self.expr(i)?;
                let idx = i.to(T::I)?;
                if let Some(v) = self.record_list(o, &idx, i.o)? {
                    return Ok(v);
                }
                match self.list(o)? {
                    Some((_, El::Lists(_))) => {
                        return err(
                            "a list inside a list can be looped over or searched with `in`, not used as a value",
                        )
                    }
                    Some((k, el)) => {
                        let s = self.element(k, i.o, &idx, false);
                        match el {
                            El::Num(true) => x(format!("i32({s})"), T::I),
                            El::Num(_) => x(s, T::F),
                            El::Vec(n, _) => x(s, T::V(n)),
                            El::Mat(n) => x(s, T::M(n)),
                            El::Lists(_) => unreachable!(),
                        }
                    }
                    None => {
                        let o = self.expr(o)?;
                        match o.t {
                            T::Array(id) => x(format!("{}[{idx}]", o.s), self.arrays[id].0),
                            T::V(_) => x(format!("{}[{idx}]", o.s), T::F),
                            T::M(n) => x(format!("{}[{idx}]", o.s), T::V(n)),
                            t => return bad(t, "a list or vector to index"),
                        }
                    }
                }
            }
            E::Call(f, a, line) => self.call(f, a).map_err(|mut e| {
                if e.line == 0 {
                    e.line = *line
                }
                e
            })?,
            _ => return err("this kind of expression does not work inside `gpu for`"),
        })
    }

    fn bin(&mut self, op: Op, a: X, b: X) -> R<X> {
        use Op::*;
        let sym = match op {
            Add => "+",
            Sub => "-",
            Mul => "*",
            Div => "/",
            Eq => "==",
            Ne => "!=",
            Lt => "<",
            Gt => ">",
            Le => "<=",
            Ge => ">=",
            _ => "",
        };
        let compare = matches!(op, Eq | Ne | Lt | Gt | Le | Ge);
        Ok(match (a.t, b.t) {
            (T::B, T::B) if matches!(op, Eq | Ne) => x(format!("({} {sym} {})", a.s, b.s), T::B),
            (T::I | T::F | T::B, T::I | T::F | T::B) => {
                let t = if matches!(op, Div | Pow) || a.t == T::F || b.t == T::F { T::F } else { T::I };
                let (a, b) = (a.to(t)?, b.to(t)?);
                match op {
                    Mod if t == T::I => x(format!("((({a} % {b}) + {b}) % {b})"), t),
                    Mod => x(format!("({a} - {b} * floor({a} / {b}))"), t),
                    Pow => x(format!("pow({a}, {b})"), t),
                    _ => x(format!("({a} {sym} {b})"), if compare { T::B } else { t }),
                }
            }
            (T::M(n), T::M(m)) if n == m && op == Mul => x(format!("({} * {})", a.s, b.s), a.t),
            (T::M(n), T::V(m)) if n == m && op == Mul => x(format!("({} * {})", a.s, b.s), b.t),
            (T::M(4), T::V(3)) if op == Mul => x(format!("({} * vec4f({}, 1.0)).xyz", a.s, b.s), b.t),
            (T::M(_), T::I | T::F) if op == Mul => x(format!("({} * {})", a.s, b.to(T::F)?), a.t),
            (T::I | T::F, T::M(_)) if op == Mul => x(format!("({} * {})", a.to(T::F)?, b.s), b.t),
            (T::M(_), T::M(_)) if matches!(op, Add | Sub) && a.t == b.t => x(format!("({} {sym} {})", a.s, b.s), a.t),
            (T::V(n), T::V(m)) if n != m => return err(format!("cannot combine a vec{n} with a vec{m}")),
            (T::V(_), _) | (_, T::V(_)) => {
                let t = if let T::V(_) = a.t { a.t } else { b.t };
                if matches!(a.t, T::M(_) | T::L(_)) || matches!(b.t, T::M(_) | T::L(_)) {
                    return err(format!("cannot combine {} with {}", show(a.t), show(b.t)));
                }
                // WGSL mixes vectors and numbers for + - * /; everything else wants two vectors
                let plain = matches!(op, Add | Sub | Mul | Div);
                let side = |v: &X| if plain && !matches!(v.t, T::V(_)) { v.to(T::F) } else { v.to(t) };
                let (a, b) = (side(&a)?, side(&b)?);
                match op {
                    Eq => x(format!("all({a} == {b})"), T::B),
                    Ne => x(format!("any({a} != {b})"), T::B),
                    Mod => x(format!("({a} - {b} * floor({a} / {b}))"), t),
                    Pow => x(format!("pow({a}, {b})"), t),
                    _ if compare => x(format!("select({0}(), {0}(1.0), {a} {sym} {b})", wgsl(t)), t),
                    _ => x(format!("({a} {sym} {b})"), t),
                }
            }
            (a, b) => return err(format!("cannot combine {} with {}", show(a), show(b))),
        })
    }
    fn vector(&mut self, v: &[X]) -> R<X> {
        let mut n = 0;
        let mut p = vec![];
        for e in v {
            match e.t {
                T::V(k) => {
                    n += k;
                    p.push(e.s.clone())
                }
                _ => {
                    n += 1;
                    p.push(e.to(T::F)?)
                }
            }
        }
        if !(2..=4).contains(&n) {
            return err(format!("a vector has 2 to 4 components, not {n}"));
        }
        Ok(x(format!("{}({})", wgsl(T::V(n)), p.join(", ")), T::V(n)))
    }

    fn call(&mut self, f: &E, a: &Args) -> R<X> {
        if let E::Lit(V::Builtin(b)) = f {
            return self.builtin(TABLE[*b as usize].name, a);
        }
        let Some(p) = self.place(f) else { return err("only named functions can be called inside `gpu for`") };
        let (V::Fn(c), _) = (self.get)(&p)? else { return err("this is not a function") };
        let d = c.def.clone();
        let mut arg = |k: usize, e: &E| match (e, d.param_types.get(k)) {
            (E::List(_) | E::Map(_), Some(Some(ty))) => self.expr_as(e, ty),
            _ => self.expr(e),
        };
        let mut args = a.pos.iter().enumerate().map(|(k, e)| arg(k, e)).collect::<R<Vec<_>>>()?;
        if args.len() > d.params.len() {
            return err(format!("`{}` takes {} arguments, got {}", d.name, d.params.len(), args.len()));
        }
        for (n, dflt) in &d.params[args.len()..] {
            args.push(match (a.named.iter().find(|x| x.0 == *n).map(|x| &x.1), dflt) {
                (Some(e), _) => arg(args.len(), e)?,
                (None, Some(e @ E::Lit(_))) => arg(args.len(), e)?,
                _ => return err(format!("`{}` needs `{n}`", d.name)),
            });
        }
        if !c.caught.is_empty() || c.this.is_some() {
            return err("use a named helper function for nested GPU calls");
        }
        self.invoke(&d, args, None)
    }

    fn invoke(&mut self, d: &Rc<FnDef>, mut args: Vec<X>, stage: Option<usize>) -> R<X> {
        for (k, (a, ty)) in args.iter_mut().zip(&d.param_types).enumerate() {
            if let Some(ty) = ty {
                *a = self.annotate(std::mem::replace(a, x("", T::Other)), ty).map_err(|mut e| {
                    e.msg = format!("`{}` parameter `{}`: {}", d.name, d.params[k].0, e.msg);
                    e
                })?;
            }
        }
        // one copy per combination of argument types, and of which elements the arguments index
        let key = format!("{stage:?} {:p} {:?}", Rc::as_ptr(d), args.iter().map(|a| (a.t, a.o)).collect::<Vec<_>>());
        let id = match self.insts.iter().position(|k| *k == key) {
            Some(i) => i,
            None => {
                self.insts.push(key);
                self.fns.push(None);
                self.insts.len() - 1
            }
        };
        if self.fns[id].is_none() {
            if self.depth > 20 {
                return err(format!("`{}` calls itself, which the GPU cannot do", d.name));
            }
            let outer = std::mem::replace(&mut self.inst, id);
            let outer_stage = std::mem::replace(&mut self.stage, stage);
            for (index, (_, slot)) in d.captures.iter().enumerate() {
                self.captures.insert((id, *slot), index);
            }
            self.depth += 1;
            let mut body = String::new();
            let mut head = vec![];
            for (k, a) in args.iter().enumerate() {
                if let Some(Some(ty)) = d.param_types.get(k) {
                    self.annotations.insert((id, k), ty.clone());
                }
                head.push(format!("p{k}: {}", wgsl(a.t)));
                self.set_local(k, &X { s: format!("p{k}"), t: a.t, o: a.o }, &mut body)?
            }
            let expected = std::mem::replace(&mut self.expected, d.return_type.clone());
            self.block(&d.body, &mut body)?;
            self.expected = expected;
            fn returns(body: &[St]) -> bool {
                body.iter().any(|s| match &s.s {
                    S::Return(Some(_)) => true,
                    S::If(arms, other) => returns(other) && arms.iter().all(|(_, block)| returns(block)),
                    _ => false,
                })
            }
            if d.return_type.as_ref().is_some_and(|ty| !matches!(ty, Type::Named(n) if &**n == "void"))
                && !returns(&d.body)
            {
                return err(format!("`{}` must return a value on every path", d.name));
            }
            self.depth -= 1;
            self.inst = outer;
            self.stage = outer_stage;
            let ret = self.rets.get(&id).copied();
            if let Some(t) = ret {
                if !matches!(d.body.last(), Some(St { s: S::Return(_), .. })) {
                    body += &format!("return {}();\n", wgsl(t))
                }
            }
            self.fns[id] = Some(format!(
                "fn f_{id}({}) {} {{\n{body}}}\n",
                head.join(", "),
                ret.map_or(String::new(), |t| format!("-> {}", wgsl(t)))
            ));
        }
        let s = args.iter().map(|a| a.s.clone()).collect::<Vec<_>>().join(", ");
        Ok(x(format!("f_{id}({s})"), self.rets.get(&id).copied().unwrap_or(T::Other)))
    }

    fn builtin(&mut self, n: &str, a: &Args) -> R<X> {
        if matches!(n, "previous" | "sample" | "history") {
            return self.read_pass(n, a);
        }
        if n == "fill" {
            let Some(E::Lit(V::Num(len))) = a.pos.first() else { return err("GPU fill needs a constant length") };
            if len.fract() != 0.0 || !(1.0..=65536.0).contains(len) {
                return err("GPU fill length must be an integer from 1 to 65536");
            }
            let value = match a.pos.as_slice() {
                [_] if a.named.is_empty() => x("0.0", T::F),
                [_, e] if a.named.is_empty() => self.expr(e)?,
                _ => return err("GPU fill takes a constant length and optional value"),
            };
            let id = self.array_id(value.t, *len as usize);
            self.fills.insert(id);
            return Ok(x(format!("fill{id}({})", value.s), T::Array(id)));
        }
        if n == "len" {
            if let Some((k, _)) = a.pos.first().map(|e| self.list(e)).transpose()?.flatten() {
                return self.length(k);
            }
        }
        let v = a.pos.iter().map(|e| self.expr(e)).collect::<R<Vec<_>>>()?;
        let need = |k: usize| {
            if v.len() == k {
                Ok(())
            } else {
                err(format!("`{n}` takes {k} argument{}, got {}", if k == 1 { "" } else { "s" }, v.len()))
            }
        };
        let f = |v: &X| match v.t {
            T::V(_) => Ok(x(v.s.clone(), v.t)),
            _ => Ok(x(v.to(T::F)?, T::F)),
        };
        // the widest of several arguments, with numbers spread over vectors
        let all = |v: &[X]| -> R<(Vec<String>, T)> {
            let mut t = v[0].t;
            for e in v {
                t = match (t, e.t) {
                    (T::V(n), T::V(m)) if n != m => return err("vectors of different sizes"),
                    (t @ T::V(_), _) | (_, t @ T::V(_)) => t,
                    (a, b) => wide(a, b).ok_or_else(|| Error::new(0, format!("`{n}` cannot take {}", show(b))))?,
                }
            }
            if t == T::B {
                t = T::I
            }
            Ok((v.iter().map(|e| e.to(t)).collect::<R<_>>()?, t))
        };
        Ok(match n {
            "len" if matches!(v.as_slice(), [X { t: T::Array(_), .. }]) => {
                let T::Array(id) = v[0].t else { unreachable!() };
                x(self.arrays[id].1.to_string(), T::I)
            }
            "abs" | "sign" => {
                need(1)?;
                let t = if v[0].t == T::B { T::I } else { v[0].t };
                x(format!("{n}({})", v[0].to(t)?), t)
            }
            "floor" | "ceil" | "trunc" | "round" if v.len() == 1 && v[0].t == T::I => x(v[0].s.clone(), T::I),
            "floor" | "ceil" | "trunc" | "sqrt" | "exp" | "log" | "log2" | "sin" | "cos" | "tan" | "asin" | "acos"
            | "atan" | "fract" | "radians" | "degrees" | "saturate" => {
                need(1)?;
                let a = f(&v[0])?;
                x(format!("{n}({})", a.s), a.t)
            }
            "round" => {
                need(1)?;
                let a = f(&v[0])?;
                x(format!("floor({} + 0.5)", a.s), a.t)
            }
            "min" | "max" if v.len() == 1 => {
                let T::V(k) = v[0].t else { return bad(v[0].t, "a vector") };
                let s = &v[0].s;
                x((1..k as usize).fold(format!("{s}.x"), |a, i| format!("{n}({a}, {s}.{})", XYZW[i])), T::F)
            }
            "min" | "max" => {
                if v.is_empty() {
                    return need(2).map(|_| unreachable!());
                }
                let (s, t) = all(&v)?;
                x(s.into_iter().reduce(|a, b| format!("{n}({a}, {b})")).unwrap(), t)
            }
            "clamp" => {
                need(3)?;
                let (s, t) = all(&v)?;
                x(format!("max(min({}, {}), {})", s[0], s[2], s[1]), t)
            }
            "mix" => {
                need(3)?;
                let (s, t) = all(&[f(&v[0])?, f(&v[1])?, f(&v[2])?])?;
                // Expanding the arithmetic changes rounding and evaluates the weight twice.
                x(format!("mix({}, {}, {})", s[0], s[1], s[2]), t)
            }
            "step" => {
                need(2)?;
                let (s, t) = all(&[f(&v[0])?, f(&v[1])?])?;
                x(format!("step({}, {})", s[0], s[1]), t)
            }
            "smoothstep" => {
                need(3)?;
                let (s, t) = all(&[f(&v[0])?, f(&v[1])?, f(&v[2])?])?;
                x(format!("smoothstep({}, {}, {})", s[0], s[1], s[2]), t)
            }
            "select" => {
                need(3)?;
                let (s, t) = all(&v[1..])?;
                x(format!("select({}, {}, {})", s[1], s[0], v[0].to(T::B)?), t)
            }
            "pow" => {
                need(2)?;
                return self.bin(Op::Pow, x(v[0].s.clone(), v[0].t), x(v[1].s.clone(), v[1].t));
            }
            "atan2" => {
                need(2)?;
                x(format!("atan2({}, {})", v[0].to(T::F)?, v[1].to(T::F)?), T::F)
            }
            "dot" | "distance" => {
                need(2)?;
                match (v[0].t, v[1].t) {
                    (T::V(a), T::V(b)) if a == b => x(format!("{n}({}, {})", v[0].s, v[1].s), T::F),
                    _ => return err(format!("`{n}` needs two vectors of the same size")),
                }
            }
            "cross" | "reflect" => {
                need(2)?;
                match (v[0].t, v[1].t) {
                    (T::V(3), T::V(3)) => x(format!("{n}({}, {})", v[0].s, v[1].s), T::V(3)),
                    _ => return err(format!("`{n}` needs two vec3s")),
                }
            }
            "length" => {
                need(1)?;
                let a = f(&v[0])?;
                x(format!("length({})", a.s), T::F)
            }
            "unit" => {
                need(1)?;
                let T::V(k) = v[0].t else { return bad(v[0].t, "a vector") };
                x(format!("normalize({})", v[0].s), T::V(k))
            }
            "normalize" => {
                need(1)?;
                let T::V(k) = v[0].t else { return bad(v[0].t, "a vector") };
                x(format!("unit{k}({})", v[0].s), v[0].t)
            }
            "vec2" | "vec3" | "vec4" => {
                let k = n.as_bytes()[3] - b'0';
                if v.len() == 1 && !matches!(v[0].t, T::V(_)) {
                    return Ok(x(v[0].to(T::V(k))?, T::V(k)));
                }
                let r = self.vector(&v)?;
                if r.t == T::V(k) {
                    r
                } else if let T::V(m) = r.t {
                    if m < k {
                        return err(format!("{n} needs {k} components, got {m}"));
                    }
                    x(format!("{}.{}", r.s, &"xyzw"[..k as usize]), T::V(k))
                } else {
                    unreachable!()
                }
            }
            "transpose" => {
                need(1)?;
                x(format!("transpose({})", v[0].s), v[0].t)
            }
            "mat3" if v.len() == 1 && v[0].t == T::M(4) => {
                x(format!("mat3x3f({0}[0].xyz, {0}[1].xyz, {0}[2].xyz)", v[0].s), T::M(3))
            }
            _ => return err(format!("`{n}` does not work inside `gpu for`")),
        })
    }

    // ------------------------------------------------------------ putting it together

    fn finish(mut self, l: &GpuLoop, over: Option<T>, body: String) -> R<Kernel> {
        let mut columns = BTreeSet::new();
        for i in &self.inputs {
            if i.access.grouped() {
                for o in i.access.writes().chain(&i.access.reads) {
                    if let O::Col(c) = o {
                        columns.insert(*c as usize);
                    } else if *o == O::Own && i.access.written() {
                        return Err(Error::new(
                            l.line,
                            "one list is indexed both by position in the loop and by the items looped over",
                        ));
                    }
                }
            }
        }
        let mut s = String::new();
        let mut slot = 0;
        let mut bind = |s: &mut String, name: &str, ty: &str, write: bool| {
            *s += &format!(
                "@group(0) @binding({slot}) var<storage, {}> {name}: array<{ty}>;\n",
                if write { "read_write" } else { "read" }
            );
            slot += 1
        };
        let mut fields = "first: i32, count: i32".to_string();
        for (k, i) in self.inputs.iter().enumerate() {
            match i.ty {
                T::L(_) => {
                    let (a, t) = (&i.access, wgsl(i.ty));
                    if a.written() || !a.reads.is_empty() {
                        bind(&mut s, &format!("L{k}"), &t, a.written() && !a.summed())
                    }
                    if a.summed() {
                        bind(&mut s, &format!("sum{k}"), "atomic<i32>", true)
                    }
                    if i.snapshot() {
                        bind(&mut s, &format!("old{k}"), &t, false)
                    }
                }
                t => fields += &format!(", u{k}: {}", wgsl(if t == T::B { T::F } else { t })),
            }
        }
        if let Some(t @ T::L(_)) = over {
            bind(&mut s, "over", &wgsl(t), false)
        }
        if !columns.is_empty() {
            bind(&mut s, "order", "f32", false)
        }
        for g in 0..self.nears.len() {
            bind(&mut s, &format!("head{g}"), "i32", false);
            bind(&mut s, &format!("next{g}"), "i32", false)
        }
        s = format!("struct Uniforms {{ {fields} }}\n{s}@group(0) @binding({slot}) var<uniform> U: Uniforms;\n{HELP}");
        for k in &self.ragged {
            s += &format!("fn has{k}(i: i32, v: f32) -> bool {{ for (var k = i32(L{k}[i]); k < i32(L{k}[i + 1]); k++) {{ if (L{k}[k] == v) {{ return true; }} }} return false; }}\n")
        }
        s += &self.record_types();
        for f in self.fns.iter_mut().filter_map(Option::take) {
            s += &f
        }
        s += &format!("@compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id: vec3u) {{\nif (i32(id.x) >= U.count) {{ return; }}\nlet i = {};\n{body}}}\n", if columns.is_empty() { "i32(id.x) + U.first" } else { "i32(order[i32(id.x) + U.first])" });
        Ok(Kernel { inputs: self.inputs, nears: self.nears, columns: columns.into_iter().collect(), wgsl: s })
    }
}

const HELP: &str = "fn unit2(v: vec2f) -> vec2f { let l = length(v); return select(v / l, v, l == 0.0); }
fn unit3(v: vec3f) -> vec3f { let l = length(v); return select(v / l, v, l == 0.0); }
fn unit4(v: vec4f) -> vec4f { let l = length(v); return select(v / l, v, l == 0.0); }
fn cell2(c: vec2i, n: u32) -> i32 { let u = bitcast<vec2u>(c) * vec2u(73856093u, 19349663u); return i32((u.x ^ u.y) % n); }
fn cell3(c: vec3i, n: u32) -> i32 { let u = bitcast<vec3u>(c) * vec3u(73856093u, 19349663u, 83492791u); return i32((u.x ^ u.y ^ u.z) % n); }
";

/// Adds the deferred sums to their list and clears them for next time.
pub fn apply_sums(ty: T, w: u8) -> String {
    let t = wgsl(ty);
    let parts = (0..w).map(|k| format!("f32(atomicExchange(&sum[i * {w} + {k}], 0))")).collect::<Vec<_>>().join(", ");
    format!("struct Uniforms {{ count: i32 }}\n@group(0) @binding(0) var<storage, read_write> list: array<{t}>;\n@group(0) @binding(1) var<storage, read_write> sum: array<atomic<i32>>;\n@group(0) @binding(2) var<uniform> U: Uniforms;\n\
        @compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id: vec3u) {{ let i = i32(id.x); if (i >= U.count) {{ return; }} list[i] += {t}({parts}) / {ONE}; }}\n")
}
/// Threads every point onto the linked list of its hash bucket; links hold index + 1 so that zero ends a list.
pub fn build_grid(dim: u8) -> String {
    format!("struct Uniforms {{ r: f32, count: i32 }}\n@group(0) @binding(0) var<storage, read> points: array<vec{dim}f>;\n@group(0) @binding(1) var<storage, read_write> head: array<atomic<i32>>;\n@group(0) @binding(2) var<storage, read_write> next: array<i32>;\n@group(0) @binding(3) var<uniform> U: Uniforms;\n{HELP}\
        @compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id: vec3u) {{ let i = i32(id.x); if (i >= U.count) {{ return; }} next[i] = atomicExchange(&head[cell{dim}(vec{dim}i(floor(points[i] * (1.0 / U.r))), arrayLength(&head))], i + 1); }}\n")
}

/// Split iterations into groups that share no element: each takes the first group free of its elements.
pub fn groups(list: &Items, columns: &[usize]) -> (Vec<f64>, Vec<usize>) {
    let n = list.len();
    let at = |i: usize, c: usize| match list {
        Items::Nums(v) => v[i] as usize,
        Items::Vecs(w, v) => v[i * *w as usize + c] as usize,
        Items::Any(_) => 0,
    };
    let mut used: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut out: Vec<Vec<f64>> = vec![];
    for i in 0..n {
        let g = (0..).find(|g| columns.iter().all(|c| used.get(&at(i, *c)).is_none_or(|u| !u.contains(g)))).unwrap();
        for c in columns {
            let k = at(i, *c);
            used.entry(k).or_default().push(g)
        }
        if out.len() <= g {
            out.resize(g + 1, vec![])
        }
        out[g].push(i as f64);
    }
    (out.concat(), out.iter().map(Vec::len).collect())
}
