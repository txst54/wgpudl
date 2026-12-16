//! Operators on values. Arithmetic works component-wise on vectors and element-wise on lists, so
//! `pos += vel * h` moves every particle.
use crate::lang::{ast::Op, Error, R};
use crate::math::*;
use crate::value::*;
use std::rc::Rc;

pub fn err<T>(m: impl Into<String>) -> R<T> {
    Err(Error::new(0, m))
}
pub fn calc(op: Op, x: f64, y: f64) -> f64 {
    match op {
        Op::Add => x + y,
        Op::Sub => x - y,
        Op::Mul => x * y,
        Op::Div => x / y,
        Op::Mod => x - y * (x / y).floor(),
        Op::Pow => x.powf(y),
        Op::Lt => (x < y) as u8 as f64,
        Op::Gt => (x > y) as u8 as f64,
        Op::Le => (x <= y) as u8 as f64,
        Op::Ge => (x >= y) as u8 as f64,
        Op::Eq => (x == y) as u8 as f64,
        _ => (x != y) as u8 as f64,
    }
}
fn arith(op: Op) -> bool {
    matches!(op, Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Mod | Op::Pow)
}
fn list(i: Items) -> V {
    V::List(Rc::new(List::new(i)))
}

pub fn bin(op: Op, a: &V, b: &V) -> R<V> {
    use Op::*;
    if let (V::Num(x), V::Num(y)) = (a, b) {
        if op == In {
            return err("`in` needs a list, range or map");
        }
        let r = calc(op, *x, *y);
        return Ok(if arith(op) { V::Num(r) } else { V::Bool(r != 0.0) });
    }
    match (op, a, b) {
        (Eq, ..) => return Ok(V::Bool(a == b)),
        (Ne, ..) => return Ok(V::Bool(a != b)),
        (In, _, V::List(l)) => return Ok(V::Bool(l.data.borrow().iter().any(|x| x == *a))),
        (In, _, V::Map(m)) => return Ok(V::Bool(m.get(a).is_some())),
        (In, V::Str(x), V::Str(y)) => return Ok(V::Bool(y.contains(&**x))),
        (Add, V::Str(x), _) => return Ok(V::str(&format!("{x}{b}"))),
        (Add, _, V::Str(y)) => return Ok(V::str(&format!("{a}{y}"))),
        (Lt | Gt | Le | Ge, V::Str(x), V::Str(y)) => {
            return Ok(V::Bool(match op {
                Lt => x < y,
                Gt => x > y,
                Le => x <= y,
                _ => x >= y,
            }))
        }
        (_, V::List(_), _) | (_, _, V::List(_)) => return lists(op, a, b),
        (_, V::Vec(n, x), V::Vec(m, y)) if n == m => {
            return Ok(V::Vec(
                *n,
                std::array::from_fn(|i| if i < *n as usize { calc(op, x[i] as f64, y[i] as f64) as f32 } else { 0.0 }),
            ))
        }
        (_, V::Vec(n, x), V::Num(y)) => {
            return Ok(V::Vec(
                *n,
                std::array::from_fn(|i| if i < *n as usize { calc(op, x[i] as f64, *y) as f32 } else { 0.0 }),
            ))
        }
        (_, V::Num(x), V::Vec(n, y)) => {
            return Ok(V::Vec(
                *n,
                std::array::from_fn(|i| if i < *n as usize { calc(op, *x, y[i] as f64) as f32 } else { 0.0 }),
            ))
        }
        (Mul, V::Mat(x), V::Mat(y)) => {
            if let Some(m) = match (&**x, &**y) {
                (Mat::M4(x), Mat::M4(y)) => Some(V::m4(mul4(x, y))),
                (Mat::M3(x), Mat::M3(y)) => Some(V::m3(mul3(x, y))),
                (Mat::M4(x), Mat::M3(y)) => Some(V::m4(mul4(x, &m4_of(y)))),
                _ => None,
            } {
                return Ok(m);
            }
        }
        (Mul, V::Mat(x), V::Vec(n, v)) => match (&**x, n) {
            (Mat::M4(m), 4) => return Ok(V::Vec(4, mul4v(m, *v))),
            (Mat::M4(m), 3) => return Ok(V::v3_of(mul4p(m, [v[0], v[1], v[2]]))),
            (Mat::M3(m), 3) => return Ok(V::v3_of(mul3v(m, [v[0], v[1], v[2]]))),
            _ => {}
        },
        (Mul, V::Quat(x), V::Quat(y)) => return Ok(V::Quat(qmul(*x, *y))),
        (Mul, V::Quat(q), V::Vec(3, v)) => return Ok(V::v3_of(mul3v(&quat_m3(*q), [v[0], v[1], v[2]]))),
        (Mul, V::Mat(m), V::Quat(q)) => {
            return bin(
                Mul,
                a,
                &match &**m {
                    Mat::M3(_) => V::m3(quat_m3(*q)),
                    _ => V::m4(m4_of(&quat_m3(*q))),
                },
            )
        }
        (Mul, V::Quat(q), V::Mat(m)) => {
            return bin(
                Mul,
                &match &**m {
                    Mat::M3(_) => V::m3(quat_m3(*q)),
                    _ => V::m4(m4_of(&quat_m3(*q))),
                },
                b,
            )
        }
        (_, V::Bool(_), _) | (_, _, V::Bool(_)) => {
            let f = |v: &V| if let V::Bool(b) = v { V::Num(*b as u8 as f64) } else { v.clone() };
            return bin(op, &f(a), &f(b));
        }
        _ => {}
    }
    let sym = match op {
        Add => "+",
        Sub => "-",
        Mul => "*",
        Div => "/",
        Mod => "%",
        Pow => "**",
        Lt => "<",
        Gt => ">",
        Le => "<=",
        Ge => ">=",
        In => "in",
        _ => "==",
    };
    err(format!("cannot compute {} {sym} {}", a.kind(), b.kind()))
}

/// One operand of an element-wise operation as a flat run of components.
enum Side<'a> {
    F(&'a [f32], usize),
    D(&'a [f64]),
    One(f64),
    V(u8, &'a [f32; 4]),
}
impl Side<'_> {
    fn width(&self) -> usize {
        match self {
            Side::F(_, n) => *n,
            Side::V(n, _) => *n as usize,
            _ => 1,
        }
    }
    fn at(&self, i: usize, k: usize) -> f64 {
        match self {
            Side::F(v, n) => v[i * n + k.min(n - 1)] as f64,
            Side::D(v) => v[i],
            Side::One(x) => *x,
            Side::V(_, c) => c[k] as f64,
        }
    }
}
fn lists(op: Op, a: &V, b: &V) -> R<V> {
    let len = |v: &V| if let V::List(l) = v { Some(l.data.borrow().len()) } else { None };
    let n = match (len(a), len(b)) {
        (Some(x), Some(y)) if x != y => {
            return err(format!("lists of {x} and {y} items do not line up (use `.concat` to join lists)"))
        }
        (x, y) => x.or(y).unwrap(),
    };
    if let (V::List(x), V::List(y)) = (a, b) {
        if Rc::ptr_eq(x, y) {
            let copy = list(y.data.borrow().copy());
            return lists(op, a, &copy);
        }
    }
    let (la, lb);
    let mut da = None;
    let mut db = None;
    if let V::List(l) = a {
        la = l.data.borrow();
        da = Some(&*la)
    }
    if let V::List(l) = b {
        lb = l.data.borrow();
        db = Some(&*lb)
    }
    fn side<'a>(v: &'a V, d: Option<&'a Items>) -> Option<Side<'a>> {
        match (v, d) {
            (_, Some(Items::Nums(v))) => Some(Side::D(v)),
            (_, Some(Items::Vecs(n, v))) => Some(Side::F(v, *n as usize)),
            (V::Num(x), _) => Some(Side::One(*x)),
            (V::Bool(x), _) => Some(Side::One(*x as u8 as f64)),
            (V::Vec(n, c), _) => Some(Side::V(*n, c)),
            _ => None,
        }
    }
    if let (Some(x), Some(y)) = (side(a, da), side(b, db)) {
        let (wx, wy) = (x.width(), y.width());
        let w = wx.max(wy);
        if wx != wy && wx != 1 && wy != 1 {
            return err(format!("cannot combine lists of vec{wx} and vec{wy}"));
        }
        if w == 1 {
            return Ok(list(Items::Nums((0..n).map(|i| calc(op, x.at(i, 0), y.at(i, 0))).collect())));
        }
        let mut out = Vec::with_capacity(n * w);
        for i in 0..n {
            for k in 0..w {
                out.push(calc(op, x.at(i, if wx == 1 { 0 } else { k }), y.at(i, if wy == 1 { 0 } else { k })) as f32)
            }
        }
        return Ok(list(Items::Vecs(w as u8, out)));
    }
    let get = |v: &V, d: Option<&Items>, i: usize| d.map_or_else(|| v.clone(), |d| d.get(i));
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        out.push(bin(op, &get(a, da, i), &get(b, db, i))?)
    }
    Ok(V::list(out))
}

pub fn neg(a: &V) -> R<V> {
    Ok(match a {
        V::Num(n) => V::Num(-n),
        V::Vec(n, c) => V::Vec(*n, c.map(|x| -x)),
        V::Quat(q) => V::Quat(q.map(|x| -x)),
        V::List(_) => bin(Op::Mul, a, &V::Num(-1.0))?,
        v => return err(format!("cannot negate {}", v.kind())),
    })
}
/// Apply a scalar function to a number, vector or list.
pub fn map1(f: fn(f64) -> f64, v: &V, name: &str) -> R<V> {
    Ok(match v {
        V::Num(n) => V::Num(f(*n)),
        V::Bool(b) => V::Num(f(*b as u8 as f64)),
        V::Vec(n, c) => V::Vec(*n, std::array::from_fn(|i| if i < *n as usize { f(c[i] as f64) as f32 } else { 0.0 })),
        V::List(l) => match &*l.data.borrow() {
            Items::Nums(v) => list(Items::Nums(v.iter().map(|x| f(*x)).collect())),
            Items::Vecs(n, v) => list(Items::Vecs(*n, v.iter().map(|x| f(*x as f64) as f32).collect())),
            Items::Any(v) => {
                let mut o = vec![];
                for x in v {
                    o.push(map1(f, x, name)?)
                }
                V::list(o)
            }
        },
        v => return err(format!("`{name}` takes a number, vector or list, got {}", v.kind())),
    })
}

pub fn position(i: f64, n: usize) -> R<usize> {
    let k = if i < 0.0 { i + n as f64 } else { i };
    if k >= 0.0 && (k as usize) < n {
        Ok(k as usize)
    } else {
        err(format!("index {i} is out of range for length {n}"))
    }
}
pub fn index(o: &V, i: &V) -> R<V> {
    Ok(match (o, i) {
        (V::List(l), V::Num(n)) => {
            let d = l.data.borrow();
            let k = position(*n, d.len())?;
            d.get(k)
        }
        (V::Vec(n, c), V::Num(i)) => V::Num(c[position(*i, *n as usize)?] as f64),
        (V::Map(m), k) => m.get(k).unwrap_or(V::Nil),
        (V::Mat(m), V::Num(i)) => match &**m {
            Mat::M4(m) => {
                let k = position(*i, 4)? * 4;
                V::Vec(4, [m[k], m[k + 1], m[k + 2], m[k + 3]])
            }
            Mat::M3(m) => {
                let k = position(*i, 3)? * 3;
                V::Vec(3, [m[k], m[k + 1], m[k + 2], 0.0])
            }
        },
        // a list of positions gathers
        (V::List(_), V::List(ix)) => {
            let mut out = Items::Any(vec![]);
            for k in ix.data.borrow().iter() {
                out.push(index(o, &k)?)
            }
            list(out)
        }
        _ => return err(format!("cannot index {} with {}", o.kind(), i.kind())),
    })
}
pub fn slice(o: &V, a: Option<f64>, b: Option<f64>, inclusive: bool) -> R<V> {
    let V::List(l) = o else { return err(format!("cannot slice {}", o.kind())) };
    let n = l.data.borrow().len() as f64;
    let fix = |x: f64| (if x < 0.0 { x + n } else { x }).clamp(0.0, n) as usize;
    let (a, b) = (a.unwrap_or(0.0), b.unwrap_or(n) + inclusive as u8 as f64);
    Ok(list(l.data.borrow().slice(fix(a), fix(b).max(fix(a)))))
}
pub fn set_index(c: &mut V, i: &V, v: V) -> R<()> {
    match (&mut *c, i) {
        (V::List(l), V::Num(n)) => {
            let k = position(*n, l.data.borrow().len())?;
            own(l).edit(|d| d.set(k, v))
        }
        (V::Map(m), k) => own_map(m).set(k.clone(), v),
        (V::Vec(n, c), V::Num(i)) => {
            let k = position(*i, *n as usize)?;
            c[k] = v.num().ok_or_else(|| Error::new(0, "vector components are numbers"))? as f32
        }
        _ => return err(format!("cannot index {} with {}", c.kind(), i.kind())),
    }
    Ok(())
}
/// Lists and maps are values: copy before writing if anyone else holds this one.
pub fn own(l: &mut Rc<List>) -> &List {
    if Rc::strong_count(l) > 1 {
        let d = l.data.borrow().copy();
        *l = Rc::new(List::new(d))
    }
    l
}
/// The same for a list the GPU is about to write: a fresh copy starts from the old one's GPU contents.
pub fn own_gpu(l: &mut Rc<List>) {
    if Rc::strong_count(l) > 1 {
        let old = l.id;
        let d = l.data.borrow().copy();
        *l = Rc::new(List::new(d));
        l.from.set(old)
    }
}
pub fn own_map(m: &mut Rc<Map>) -> &Map {
    if Rc::strong_count(m) > 1 {
        *m = Rc::new(m.copy())
    }
    m
}

/// `.xy` style reads.
pub fn swizzle(o: &V, n: u8, ix: [u8; 4]) -> Option<V> {
    let (m, c) = match o {
        V::Vec(m, c) => (*m, c),
        V::Quat(c) => (4, c),
        _ => return None,
    };
    if ix[..n as usize].iter().any(|i| *i >= m) {
        return None;
    }
    Some(if n == 1 {
        V::Num(c[ix[0] as usize] as f64)
    } else {
        V::Vec(n, std::array::from_fn(|k| if k < n as usize { c[ix[k] as usize] } else { 0.0 }))
    })
}
pub fn set_swizzle(o: &mut V, n: u8, ix: [u8; 4], v: &V) -> R<()> {
    let c = match o {
        V::Vec(m, c) if ix[..n as usize].iter().all(|i| i < m) => c,
        o => return err(format!("{} has no such component", o.kind())),
    };
    let src = match v {
        V::Num(x) => [*x as f32; 4],
        V::Vec(m, x) if *m == n => *x,
        v => return err(format!("cannot store {} in {n} components", v.kind())),
    };
    for k in 0..n as usize {
        c[ix[k] as usize] = src[k]
    }
    Ok(())
}

/// Build a vector from numbers and smaller vectors.
pub fn vector(parts: &[V]) -> R<V> {
    let (mut c, mut n) = ([0f32; 4], 0);
    for p in parts {
        match p {
            V::Num(x) if n < 4 => {
                c[n] = *x as f32;
                n += 1
            }
            V::Bool(x) if n < 4 => {
                c[n] = *x as u8 as f32;
                n += 1
            }
            V::Vec(m, x) if n + *m as usize <= 4 => {
                c[n..n + *m as usize].copy_from_slice(&x[..*m as usize]);
                n += *m as usize
            }
            V::Num(_) | V::Vec(..) => return err("vectors have at most 4 components; use [ ] for a list"),
            v => return err(format!("(a, b) builds a vector of numbers, but found {}; use [ ] for a list", v.kind())),
        }
    }
    Ok(V::Vec(n as u8, c))
}
