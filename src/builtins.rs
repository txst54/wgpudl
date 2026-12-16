//! The standard library.
use crate::camera::Camera;
use crate::gpu::{self, Buf, TargetSpec, TexData, TexSpec};
use crate::host::Text;
use crate::lang::{Error, R};
use crate::math::*;
use crate::ops::{self, bin};
use crate::value::*;
use crate::vm::Vm;
use std::rc::Rc;

pub struct Builtin {
    pub name: &'static str,
    pub f: fn(&mut Vm, &CallArgs) -> R<V>,
    /// Scalar functions map over numbers, vectors and lists.
    pub math: Option<fn(f64) -> f64>,
    /// Reads something that changes by itself, so results cannot be cached.
    pub volatile: bool,
    /// Applied to each item when an argument is a list.
    pub each: bool,
}

const fn f(name: &'static str, f: fn(&mut Vm, &CallArgs) -> R<V>) -> Builtin {
    Builtin { name, f, math: None, volatile: false, each: false }
}
const fn v(name: &'static str, f: fn(&mut Vm, &CallArgs) -> R<V>) -> Builtin {
    Builtin { name, f, math: None, volatile: true, each: false }
}
const fn e(name: &'static str, f: fn(&mut Vm, &CallArgs) -> R<V>) -> Builtin {
    Builtin { name, f, math: None, volatile: false, each: true }
}
const fn m(name: &'static str, g: fn(f64) -> f64) -> Builtin {
    Builtin { name, f: |_, a| a.err("expected one argument"), math: Some(g), volatile: false, each: false }
}

fn sign(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        x
    }
}

pub static TABLE: &[Builtin] = &[
    m("abs", f64::abs),
    m("floor", f64::floor),
    m("ceil", f64::ceil),
    m("round", |x| (x + 0.5).floor()),
    m("trunc", f64::trunc),
    m("fract", |x| x - x.floor()),
    m("sign", sign),
    m("sqrt", f64::sqrt),
    m("exp", f64::exp),
    m("log", f64::ln),
    m("log2", f64::log2),
    m("sin", f64::sin),
    m("cos", f64::cos),
    m("tan", f64::tan),
    m("asin", f64::asin),
    m("acos", f64::acos),
    m("atan", f64::atan),
    m("radians", f64::to_radians),
    m("degrees", f64::to_degrees),
    m("saturate", |x| x.clamp(0.0, 1.0)),
    e("atan2", |_, a| Ok(V::Num(a.num(0, "y")?.atan2(a.num(1, "x")?)))),
    e("pow", |_, a| bin(crate::lang::ast::Op::Pow, a.want(0, "x")?, a.want(1, "y")?)),
    f("min", |_, a| extreme(a, |x, y| if y < x { y } else { x })),
    f("max", |_, a| extreme(a, |x, y| if y > x { y } else { x })),
    f("clamp", |_, a| {
        let lo = extreme(&args([a.want(0, "x")?.clone(), a.want(2, "hi")?.clone()]), f64::min)?;
        extreme(&args([lo, a.want(1, "lo")?.clone()]), f64::max)
    }),
    e("mix", |_, a| {
        let (x, y, t) = (a.want(0, "a")?, a.want(1, "b")?, a.want(2, "t")?);
        use crate::lang::ast::Op::*;
        bin(Add, &bin(Mul, x, &bin(Sub, &V::Num(1.0), t)?)?, &bin(Mul, y, t)?)
    }),
    e("step", |_, a| Ok(V::Num((a.num(1, "x")? >= a.num(0, "edge")?) as u8 as f64))),
    e("smoothstep", |_, a| {
        let (l, h, x) = (a.num(0, "lo")?, a.num(1, "hi")?, a.num(2, "x")?);
        let t = ((x - l) / (h - l)).clamp(0.0, 1.0);
        Ok(V::Num(t * t * (3.0 - 2.0 * t)))
    }),
    e("select", |_, a| {
        Ok(if a.want(0, "condition")?.truthy() { a.want(1, "then")?.clone() } else { a.want(2, "otherwise")?.clone() })
    }),
    // vectors
    e("dot", |_, a| match (a.want(0, "a")?, a.want(1, "b")?) {
        (V::Vec(n, x), V::Vec(m, y)) if n == m => Ok(V::Num((0..*n as usize).map(|i| x[i] as f64 * y[i] as f64).sum())),
        (V::Quat(x), V::Quat(y)) => Ok(V::Num((0..4).map(|i| x[i] as f64 * y[i] as f64).sum())),
        (x, y) => a.err(format!("`dot` needs two vectors, got {} and {}", x.kind(), y.kind())),
    }),
    e("cross", |_, a| Ok(V::v3_of(cross(a.v3(0, "a")?, a.v3(1, "b")?)))),
    e("length", |_, a| Ok(V::Num(length(a, 0)?))),
    e("distance", |_, a| {
        Ok(V::Num(length(&args([bin(crate::lang::ast::Op::Sub, a.want(0, "a")?, a.want(1, "b")?)?]), 0)?))
    }),
    e("normalize", normalize),
    e("unit", normalize),
    e("reflect", |_, a| {
        let (i, n) = (a.v3(0, "i")?, a.v3(1, "n")?);
        Ok(V::v3_of(sub(i, scale(n, 2.0 * dot(i, n)))))
    }),
    f("vec2", |_, a| splat(a, 2)),
    f("vec3", |_, a| splat(a, 3)),
    f("vec4", |_, a| splat(a, 4)),
    // matrices and rotations
    f("mat3", |_, a| match a.pos.first() {
        None => Ok(V::m3(ID3)),
        Some(V::Mat(m)) => Ok(V::m3(match &**m {
            Mat::M3(m) => *m,
            Mat::M4(m) => m3_of(m),
        })),
        Some(V::Quat(q)) => Ok(V::m3(quat_m3(*q))),
        Some(V::List(l)) if matches!(l.data.borrow().iter().next(), Some(V::List(_))) => {
            rows(l, |a| Ok(V::m3(flat::<9>(a)?)))
        }
        _ => Ok(V::m3(flat::<9>(a)?)),
    }),
    f("mat4", |_, a| match a.pos.first() {
        None => Ok(V::m4(ID4)),
        Some(V::Mat(m)) => Ok(V::m4(match &**m {
            Mat::M3(m) => m4_of(m),
            Mat::M4(m) => *m,
        })),
        Some(V::Quat(q)) => Ok(V::m4(m4_of(&quat_m3(*q)))),
        Some(V::List(l)) if matches!(l.data.borrow().iter().next(), Some(V::List(_))) => {
            rows(l, |a| Ok(V::m4(flat::<16>(a)?)))
        }
        _ => Ok(V::m4(flat::<16>(a)?)),
    }),
    e("translate", |_, a| Ok(V::m4(translation(a.v3(0, "by")?)))),
    e("scale", |_, a| {
        Ok(V::m4(scaling(match a.want(0, "by")? {
            V::Num(n) => [*n as f32; 3],
            _ => a.v3(0, "by")?,
        })))
    }),
    e("rotate", |_, a| Ok(V::m4(rotate4(&ID4, a.num(0, "angle")?, a.v3(1, "axis")?)))),
    // rotation about x, then y, then z, rounded once
    e("euler", |_, a| Ok(V::m4(euler(a.num(0, "x")?, a.num_or(1, "y", 0.0)?, a.num_or(2, "z", 0.0)?)))),
    e("quat", |_, a| match a.pos.first() {
        None => Ok(V::Quat([0.0, 0.0, 0.0, 1.0])),
        Some(V::Mat(m)) => Ok(V::Quat(match &**m {
            Mat::M3(m) => m3_quat(m),
            Mat::M4(m) => m3_quat(&m3_of(m)),
        })),
        Some(V::Vec(4, c)) => Ok(V::Quat(*c)),
        _ => Ok(V::Quat(quat_axis(a.v3(0, "axis")?, a.num(1, "angle")?))),
    }),
    e("slerp", |_, a| match (a.want(0, "a")?, a.want(1, "b")?) {
        (V::Quat(x), V::Quat(y)) => Ok(V::Quat(slerp(*x, *y, a.num(2, "t")?))),
        (x, y) => a.err(format!("`slerp` blends quaternions, got {} and {}", x.kind(), y.kind())),
    }),
    e("inverse", |_, a| match a.want(0, "m")? {
        V::Mat(m) => Ok(match &**m {
            Mat::M4(m) => V::m4(inverse4(m)),
            Mat::M3(m) => V::m3(m3_of(&inverse4(&m4_of(m)))),
        }),
        V::Quat(q) => Ok(V::Quat([-q[0], -q[1], -q[2], q[3]])),
        v => a.err(format!("cannot invert {}", v.kind())),
    }),
    e("transpose", |_, a| match a.want(0, "m")? {
        V::Mat(m) => Ok(match &**m {
            Mat::M4(m) => V::m4(transpose4(m)),
            Mat::M3(m) => V::m3(m3_of(&transpose4(&m4_of(m)))),
        }),
        v => a.err(format!("cannot transpose {}", v.kind())),
    }),
    f("perspective", |_, a| {
        Ok(V::m4(perspective(
            a.num(0, "fov")?,
            a.num(1, "aspect")?,
            a.num_or(2, "near", 0.1)?,
            a.num_or(3, "far", 1000.0)?,
        )))
    }),
    f("ortho", |_, a| {
        Ok(V::m4(ortho(
            a.num(0, "left")?,
            a.num(1, "right")?,
            a.num(2, "bottom")?,
            a.num(3, "top")?,
            a.num_or(4, "near", -1.0)?,
            a.num_or(5, "far", 1.0)?,
        )))
    }),
    f("lookat", |_, a| Ok(V::m4(look_at(a.v3(0, "eye")?, a.v3(1, "target")?, a.v3_or(2, "up", [0.0, 1.0, 0.0])?)))),
    // lists
    f("len", |_, a| {
        Ok(V::Num(match a.want(0, "list")? {
            V::List(l) => l.data.borrow().len(),
            V::Map(m) => m.keys.borrow().len(),
            V::Str(s) => s.chars().count(),
            V::Native(n) => return Ok(n.get("len").or_else(|| n.get("count")).unwrap_or(V::Num(0.0))),
            v => return a.err(format!("{} has no length", v.kind())),
        } as f64))
    }),
    f("fill", |_, a| {
        let n = a.num(0, "n")?;
        let x = a.get(1, "value").cloned().unwrap_or(V::Num(0.0));
        Ok(match x {
            V::Num(x) => V::nums(vec![x; n as usize]),
            V::Vec(k, c) => V::vecs(k, c[..k as usize].repeat(n as usize)),
            x => V::list(vec![x; n as usize]),
        })
    }),
    // vectors hold 32-bit floats, lists of numbers 64-bit ones
    f("list", |_, a| {
        Ok(match a.want(0, "items")? {
            V::Vec(n, c) => V::nums(c[..*n as usize].iter().map(|x| *x as f64).collect()),
            V::List(l) => V::List(l.clone()),
            v => V::list(vec![v.clone()]),
        })
    }),
    f("sum", |_, a| {
        let V::List(l) = a.want(0, "list")? else { return a.err("`sum` takes a list") };
        let mut t = V::Num(0.0);
        for (i, x) in l.data.borrow().iter().enumerate() {
            t = if i == 0 { x } else { bin(crate::lang::ast::Op::Add, &t, &x)? }
        }
        Ok(t)
    }),
    f("merge", |_, a| match a.want(0, "items")? {
        V::List(l) if matches!(&*l.data.borrow(), Items::Any(v) if matches!(v.first(), Some(V::List(_)))) => {
            let mut o = Items::Any(vec![]);
            for x in l.data.borrow().iter() {
                let V::List(x) = &x else { return a.err("`merge` joins lists of lists, or meshes") };
                o.extend(&x.data.borrow())
            }
            Ok(V::List(Rc::new(List::new(o))))
        }
        _ => crate::geo::merge(a),
    }),
    // meshes
    f("box", |_, a| crate::geo::cuboid(a)),
    f("plane", |_, a| crate::geo::plane(a)),
    f("sphere", |_, a| crate::geo::sphere(a)),
    f("mesh", |_, a| crate::geo::custom(a)),
    f("bvh", |_, a| crate::geo::bvh(a)),
    f("grid", |_, a| crate::topology::grid(a)),
    f("topology", |_, a| crate::topology::build(a)),
    f("near", |_, a| a.err("near is only available in a gpu for loop")),
    f("rig", |vm, a| crate::rig::load(&text_file(vm, a)?).or_else(|e| a.err(e))),
    f("obj", |vm, a| Ok(crate::geo::obj(&text_file(vm, a)?))),
    // files
    f("file", |vm, a| Ok(V::str(&text_file(vm, a)?))),
    f("json", |vm, a| {
        serde_json::from_str(&text_file(vm, a)?).map(|j| from_json(&j)).map_err(|e| Error::new(a.line, e.to_string()))
    }),
    // gpu resources
    f("buffer", |_, a| Ok(V::native(Buf { id: fresh_id(), count: a.num(0, "count")? as usize }))),
    f("history", |_, a| a.err("history is available in render functions")),
    f("previous", |_, a| a.err("previous is available in sampled pass functions")),
    f("sample", |_, a| a.err("sample is available in render functions")),
    f("texture", texture),
    f("target", target),
    f("copy", |vm, a| {
        let Some(g) = &mut vm.gpu else { return Ok(V::Nil) };
        g.copy(a.want(0, "from")?, a.want(1, "to")?).map(|_| V::Nil).map_err(|e| Error::new(a.line, e))
    }),
    f("read", |vm, a| {
        vm.host.reads.push((a.want(0, "buffer")?.clone(), a.want(1, "then")?.clone()));
        Ok(V::Nil)
    }),
    // the world outside
    f("canvas", canvas),
    f("camera", camera),
    f("random", |_, a| {
        Ok(V::native(crate::random::Rng::new(&match a.get(0, "seed") {
            Some(v) => v.to_string(),
            None => "0".into(),
        })))
    }),
    v("held", |vm, a| {
        let k = a.str(0, "key")?;
        Ok(V::Bool(vm.host.held.contains(&k.to_lowercase())))
    }),
    f("print", |vm, a| {
        let s = a.pos.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(" ");
        vm.host.log.push(s);
        Ok(V::Nil)
    }),
    f("text", |vm, a| {
        let t = Text {
            text: a.want(0, "text")?.to_string(),
            x: a.num(1, "x")?,
            y: a.num(2, "y")?,
            font: a.get(3, "font").map_or("16px sans-serif".into(), |f| f.to_string()),
            color: a.get(4, "color").and_then(V::v4).unwrap_or([1.0; 4]),
        };
        vm.host.texts.push(t);
        Ok(V::Nil)
    }),
    f("hud", |vm, a| {
        vm.host.hud = Some(a.want(0, "text")?.to_string());
        Ok(V::Nil)
    }),
    f("after", |vm, a| {
        vm.host.timers.push((a.num(0, "seconds")?, a.want(1, "then")?.clone(), false));
        Ok(V::Nil)
    }),
    f("repeat", |vm, a| {
        vm.host.timers.push((a.num(0, "seconds")?, a.want(1, "then")?.clone(), true));
        Ok(V::Nil)
    }),
    f("num", |_, a| match a.want(0, "text")? {
        V::Str(s) => Ok(s.trim().parse().map_or(V::Nil, V::Num)),
        v => v.num().map_or_else(|| a.err(format!("cannot turn {} into a number", v.kind())), |n| Ok(V::Num(n))),
    }),
    f("str", |_, a| Ok(V::str(&a.want(0, "value")?.to_string()))),
    f("type", |_, a| Ok(V::str(a.want(0, "value")?.kind().rsplit(' ').next().unwrap()))),
];

pub fn find(name: &str) -> Option<V> {
    match name {
        "screen" => return Some(V::str("screen")),
        _ => {}
    }
    TABLE.iter().position(|b| b.name == name).map(|i| V::Builtin(i as u16))
}

pub fn args<const N: usize>(a: [V; N]) -> CallArgs {
    CallArgs { pos: a.into(), ..Default::default() }
}

pub fn call(vm: &mut Vm, b: &Builtin, a: &CallArgs) -> R<V> {
    if let Some(g) = b.math {
        return ops::map1(g, a.want(0, "x")?, b.name);
    }
    if !b.each || !a.pos.iter().any(|x| matches!(x, V::List(_))) {
        return (b.f)(vm, a);
    }
    let mut n = None;
    for x in &a.pos {
        if let V::List(l) = x {
            let k = l.data.borrow().len();
            if n.is_some_and(|n| n != k) {
                return a.err(format!("`{}` was given lists of different lengths", b.name));
            }
            n = Some(k)
        }
    }
    let mut out = Items::Any(vec![]);
    for i in 0..n.unwrap() {
        let one = CallArgs {
            pos: a.pos.iter().map(|x| if let V::List(l) = x { l.data.borrow().get(i) } else { x.clone() }).collect(),
            named: vec![],
            line: a.line,
        };
        out.push((b.f)(vm, &one)?);
    }
    Ok(V::List(Rc::new(List::new(out))))
}

fn normalize(_: &mut Vm, a: &CallArgs) -> R<V> {
    match a.want(0, "v")? {
        V::Quat(q) => Ok(V::Quat(qnorm(*q))),
        v => {
            let l = length(a, 0)?;
            if l == 1.0 || l == 0.0 {
                Ok(v.clone())
            } else {
                bin(crate::lang::ast::Op::Mul, v, &V::Num(1.0 / l))
            }
        }
    }
}
fn length(a: &CallArgs, i: usize) -> R<f64> {
    match a.want(i, "v")? {
        V::Vec(n, c) => Ok(c[..*n as usize].iter().map(|x| *x as f64 * *x as f64).sum::<f64>().sqrt()),
        V::Num(x) => Ok(x.abs()),
        v => a.err(format!("expected a vector, got {}", v.kind())),
    }
}
/// `min(a, b, ...)` component-wise, or `min(list)`.
fn extreme(a: &CallArgs, g: fn(f64, f64) -> f64) -> R<V> {
    fn two(x: &V, y: &V, g: fn(f64, f64) -> f64, a: &CallArgs) -> R<V> {
        Ok(match (x, y) {
            (V::Num(x), V::Num(y)) => V::Num(g(*x, *y)),
            (V::Vec(n, x), V::Vec(m, y)) if n == m => {
                V::Vec(*n, std::array::from_fn(|i| g(x[i] as f64, y[i] as f64) as f32))
            }
            (V::Vec(n, x), V::Num(y)) | (V::Num(y), V::Vec(n, x)) => {
                V::Vec(*n, std::array::from_fn(|i| if i < *n as usize { g(x[i] as f64, *y) as f32 } else { 0.0 }))
            }
            (V::List(l), o) | (o, V::List(l)) => {
                let l = l.data.borrow();
                let mut out = Items::Any(vec![]);
                for i in 0..l.len() {
                    let p = if let V::List(q) = o {
                        let q = q.data.borrow();
                        if q.len() != l.len() {
                            return a.err("lists of different lengths");
                        }
                        q.get(i)
                    } else {
                        o.clone()
                    };
                    out.push(two(&l.get(i), &p, g, a)?)
                }
                V::List(Rc::new(List::new(out)))
            }
            (x, y) => return a.err(format!("cannot compare {} with {}", x.kind(), y.kind())),
        })
    }
    if let [V::Vec(n, c)] = &a.pos[..] {
        return Ok(V::Num(c[..*n as usize].iter().map(|x| *x as f64).reduce(g).unwrap()));
    }
    if let [V::List(l)] = &a.pos[..] {
        let l = l.data.borrow();
        if l.is_empty() {
            return Ok(V::Nil);
        }
        let mut b = l.get(0);
        for i in 1..l.len() {
            b = two(&b, &l.get(i), g, a)?
        }
        return Ok(b);
    }
    let mut it = a.pos.iter();
    let mut b = it.next().cloned().ok_or_else(|| Error::new(a.line, "expected arguments"))?;
    for x in it {
        b = two(&b, x, g, a)?
    }
    Ok(b)
}
fn splat(a: &CallArgs, n: u8) -> R<V> {
    if let [V::Num(x)] = &a.pos[..] {
        return Ok(V::Vec(n, std::array::from_fn(|i| if i < n as usize { *x as f32 } else { 0.0 })));
    }
    let V::Vec(m, c) = ops::vector(&a.pos)? else { unreachable!() };
    if m < n {
        return a.err(format!("vec{n} needs {n} components, got {m}"));
    }
    Ok(V::Vec(n, std::array::from_fn(|i| if i < n as usize { c[i] } else { 0.0 })))
}
/// Matrix entries: numbers, columns, or one flat list.
/// A list of lists of numbers makes a list of matrices.
fn rows(l: &List, f: fn(&CallArgs) -> R<V>) -> R<V> {
    Ok(V::list(l.data.borrow().iter().map(|x| f(&args([x]))).collect::<R<_>>()?))
}
fn flat<const N: usize>(a: &CallArgs) -> R<[f32; N]> {
    let mut out = vec![];
    fn add(v: &V, out: &mut Vec<f32>) {
        match v {
            V::Num(n) => out.push(*n as f32),
            V::Vec(n, c) => out.extend(&c[..*n as usize]),
            V::List(l) => {
                for x in l.data.borrow().iter() {
                    add(&x, out)
                }
            }
            _ => {}
        }
    }
    for v in &a.pos {
        add(v, &mut out)
    }
    let n = out.len();
    out.try_into().map_err(|_| Error::new(a.line, format!("expected {N} numbers, got {n}")))
}

fn text_file(vm: &Vm, a: &CallArgs) -> R<String> {
    let n = a.str(0, "file")?;
    vm.host.text(&n).map_or_else(|| a.err(format!("file \"{n}\" was not found")), Ok)
}
fn from_json(j: &serde_json::Value) -> V {
    use serde_json::Value as J;
    match j {
        J::Null => V::Nil,
        J::Bool(b) => V::Bool(*b),
        J::Number(n) => V::Num(n.as_f64().unwrap_or(0.0)),
        J::String(s) => V::str(s),
        J::Array(a) => V::list(a.iter().map(from_json).collect()),
        J::Object(o) => V::map(o.iter().map(|(k, v)| (k.as_str(), from_json(v))).collect()),
    }
}

fn canvas(vm: &mut Vm, a: &CallArgs) -> R<V> {
    let h = &mut vm.host;
    if a.get(0, "width").is_some() {
        h.size = (a.num(0, "width")? as u32, a.num(1, "height")? as u32)
    } else {
        h.fill = true
    }
    if let Some(c) = a.get(99, "clear") {
        h.clear = c.v4().ok_or_else(|| Error::new(a.line, "`clear` is a colour"))?
    }
    h.antialias = a.flag("antialias", true);
    if let Some(origin) = a.get(99, "origin") {
        h.bottom_left = match origin.to_string().as_str() {
            "bottom-left" => true,
            "top-left" => false,
            _ => return Err(Error::new(a.line, "origin must be top-left or bottom-left")),
        };
    }
    if let Some(t) = a.get(99, "title") {
        h.title = Some(t.to_string())
    }
    Ok(V::Nil)
}
fn camera(vm: &mut Vm, a: &CallArgs) -> R<V> {
    let c = Camera::new(
        a.v3_or(0, "eye", [0.0, 0.0, 5.0])?,
        a.v3_or(1, "target", [0.0; 3])?,
        a.v3_or(9, "up", [0.0, 1.0, 0.0])?,
        a.num_or(2, "fov", 45.0)?,
        a.num_or(3, "near", 0.1)?,
        a.num_or(4, "far", 1000.0)?,
    );
    if a.get(5, "aspect").is_some() {
        c.aspect.set(Some(a.num(5, "aspect")?))
    }
    c.ortho.set(a.num_or(6, "ortho", 0.0)?);
    c.canvas.set(vm.host.size.0 as f64 / vm.host.size.1 as f64);
    let c = Rc::new(c);
    vm.host.camera = Some(c.clone());
    Ok(V::Native(c))
}
fn texture(_: &mut Vm, a: &CallArgs) -> R<V> {
    let data = match a.want(0, "data")? {
        V::Str(s) => TexData::File(s.clone()),
        V::List(l) => {
            let n = match &*l.data.borrow() {
                Items::Vecs(k, v) => {
                    if *k == 1 {
                        v.len()
                    } else {
                        v.len()
                    }
                }
                d => d.len(),
            };
            let t = (n as f64 / 4.0).ceil();
            let w = a.num_or(1, "width", t.sqrt().ceil())?;
            TexData::List(l.clone(), w as u32, a.num_or(2, "height", (t / w).ceil())? as u32)
        }
        v => return a.err(format!("a texture is made from a file name or a list, not {}", v.kind())),
    };
    let nearest = a.flag("nearest", matches!(data, TexData::List(..)));
    Ok(V::native(TexSpec {
        id: fresh_id(),
        data,
        nearest,
        repeat: a.flag("repeat", false),
        flip: a.flag("flip", false),
    }))
}
fn target(vm: &mut Vm, a: &CallArgs) -> R<V> {
    let (w, h) =
        (a.num_or(0, "width", vm.host.size.0 as f64)? as u32, a.num_or(1, "height", vm.host.size.1 as f64)? as u32);
    let one = |v: &V| match v {
        V::Str(s) => gpu::format_of(s).ok_or_else(|| Error::new(a.line, format!("unknown format \"{s}\""))),
        v => a.err(format!("`format` is a string, not {}", v.kind())),
    };
    let mut formats = match a.get(2, "format") {
        None => vec![wgpu::TextureFormat::Rgba8Unorm],
        Some(V::List(l)) => l.data.borrow().iter().map(|v| one(&v)).collect::<R<_>>()?,
        Some(v) => vec![one(v)?],
    };
    let layout = if let Some(v) = a.get(99, "layout") {
        if a.get(2, "format").is_some() {
            return a.err("layout determines the target format");
        }
        let V::Fn(f) = v else { return a.err("layout needs a function with a record or array return type") };
        let Some(layout) = crate::kernel::outputs::Layout::from_return(f.def.return_type.as_ref())? else {
            return a.err("layout needs a function with a record or array return type");
        };
        formats = layout.formats;
        Some(layout.ty)
    } else {
        None
    };
    let only_depth = formats == [wgpu::TextureFormat::Depth32Float];
    if only_depth {
        formats.clear()
    }
    Ok(V::native(TargetSpec {
        layout,
        id: fresh_id(),
        w,
        h,
        formats,
        depth: only_depth || a.flag("depth", true),
        nearest: a.flag("nearest", false),
        clear: a.get(99, "clear").and_then(V::v4).unwrap_or([0.0; 4]),
        made: Default::default(),
    }))
}

// ---------------------------------------------------------------- methods

/// Methods that change their receiver.
pub const MUTATORS: &[&str] = &["push", "pop", "insert", "remove", "clear", "extend", "truncate"];

pub fn mutate(c: &mut V, n: &str, a: CallArgs) -> R<V> {
    match c {
        V::List(l) => {
            let l = ops::own(l);
            let len = l.data.borrow().len();
            Ok(match n {
                "push" => {
                    for x in a.pos {
                        l.edit(|d| d.push(x.clone()))
                    }
                    V::Nil
                }
                "pop" => {
                    if len == 0 {
                        V::Nil
                    } else {
                        l.edit(|d| d.remove(len - 1))
                    }
                }
                "insert" => {
                    let i = (a.num(0, "at")? as usize).min(len);
                    l.edit(|d| d.insert(i, a.pos[1].clone()));
                    V::Nil
                }
                "remove" => {
                    let i = ops::position(a.num(0, "at")?, len)?;
                    l.edit(|d| d.remove(i))
                }
                "clear" => {
                    l.edit(|d| *d = Items::Any(vec![]));
                    V::Nil
                }
                "truncate" => {
                    let k = a.num(0, "len")? as usize;
                    l.edit(|d| *d = d.slice(0, k.min(d.len())));
                    V::Nil
                }
                _ => {
                    let V::List(o) = a.want(0, "items")? else { return a.err("`extend` takes a list") };
                    l.edit(|d| d.extend(&o.data.borrow()));
                    V::Nil
                }
            })
        }
        V::Map(m) => {
            let m = ops::own_map(m);
            match n {
                "remove" => Ok(m.remove(a.want(0, "key")?).unwrap_or(V::Nil)),
                "clear" => {
                    m.keys.borrow_mut().clear();
                    m.vals.borrow_mut().clear();
                    m.ix.borrow_mut().clear();
                    Ok(V::Nil)
                }
                _ => a.err(format!("a map has no method `{n}`")),
            }
        }
        c => a.err(format!("{} has no method `{n}`", c.kind())),
    }
}

pub fn method(vm: &mut Vm, o: &V, n: &str, a: CallArgs) -> R<V> {
    let list = |i| V::List(Rc::new(List::new(i)));
    match o {
        V::List(l) => {
            let items = || l.data.borrow().iter().collect::<Vec<V>>();
            Ok(match n {
                "map" => {
                    let mut o = Items::Any(vec![]);
                    for (i, x) in items().into_iter().enumerate() {
                        o.push(vm.apply(a.want(0, "f")?, &[x, V::Num(i as f64)])?)
                    }
                    list(o)
                }
                "filter" => {
                    let mut o = Items::Any(vec![]);
                    for (i, x) in items().into_iter().enumerate() {
                        if vm.apply(a.want(0, "f")?, &[x.clone(), V::Num(i as f64)])?.truthy() {
                            o.push(x)
                        }
                    }
                    list(o)
                }
                "any" => {
                    for x in items() {
                        if vm.apply(a.want(0, "f")?, &[x])?.truthy() {
                            return Ok(V::Bool(true));
                        }
                    }
                    V::Bool(false)
                }
                "all" => {
                    for x in items() {
                        if !vm.apply(a.want(0, "f")?, &[x])?.truthy() {
                            return Ok(V::Bool(false));
                        }
                    }
                    V::Bool(true)
                }
                "find" => {
                    for (i, x) in items().into_iter().enumerate() {
                        if match a.want(0, "f")? {
                            g @ (V::Fn(_) | V::Builtin(_)) => vm.apply(g, &[x])?.truthy(),
                            v => *v == x,
                        } {
                            return Ok(V::Num(i as f64));
                        }
                    }
                    V::Nil
                }
                "reduce" => {
                    let mut t = a.want(1, "start")?.clone();
                    for x in items() {
                        t = vm.apply(a.want(0, "f")?, &[t, x])?
                    }
                    t
                }
                "concat" => {
                    let mut d = l.data.borrow().copy();
                    for o in &a.pos {
                        let V::List(o) = o else { return a.err("`concat` takes lists") };
                        d.extend(&o.data.borrow())
                    }
                    list(d)
                }
                "reverse" => {
                    let mut v = items();
                    v.reverse();
                    V::list(v)
                }
                "sort" => {
                    let mut k = vec![];
                    for x in items() {
                        let key = match a.get(0, "by") {
                            Some(f) => vm.apply(f, &[x.clone()])?,
                            None => x.clone(),
                        };
                        k.push((key, x))
                    }
                    k.sort_by(|x, y| match (&x.0, &y.0) {
                        (V::Str(x), V::Str(y)) => x.cmp(y),
                        (x, y) => x.num().partial_cmp(&y.num()).unwrap_or(std::cmp::Ordering::Equal),
                    });
                    V::list(k.into_iter().map(|x| x.1).collect())
                }
                "flat" => {
                    let mut o = Items::Any(vec![]);
                    for x in items() {
                        match x {
                            V::List(x) => o.extend(&x.data.borrow()),
                            x => o.push(x),
                        }
                    }
                    list(o)
                }
                "unique" => {
                    let mut seen = std::collections::HashSet::new();
                    V::list(items().into_iter().filter(|x| seen.insert(x.key())).collect())
                }
                "join" => V::str(
                    &items()
                        .iter()
                        .map(|x| x.to_string())
                        .collect::<Vec<_>>()
                        .join(&a.get(0, "by").map_or(String::new(), |s| s.to_string())),
                ),
                "sum" | "min" | "max" | "merge" => {
                    let b = TABLE.iter().find(|b| b.name == n).unwrap();
                    (b.f)(vm, &args([o.clone()]))?
                }
                _ => return a.err(format!("a list has no method `{n}`")),
            })
        }
        V::Map(m) => Ok(match n {
            "keys" => V::list(m.keys.borrow().clone()),
            "values" => V::list(m.vals.borrow().clone()),
            _ => return a.err(format!("a map has no method `{n}`")),
        }),
        V::Str(s) => Ok(match n {
            "split" => {
                let d = a.get(0, "by").map_or(" ".to_string(), |v| v.to_string());
                V::list(s.split(&*d).filter(|p| !p.is_empty() || d != " ").map(V::str).collect())
            }
            "lines" => V::list(s.lines().map(V::str).collect()),
            "words" => V::list(s.split_whitespace().map(V::str).collect()),
            "upper" => V::str(&s.to_uppercase()),
            "lower" => V::str(&s.to_lowercase()),
            "trim" => V::str(s.trim()),
            "replace" => V::str(&s.replace(&*a.str(0, "old")?, &a.str(1, "new")?)),
            "starts" => V::Bool(s.starts_with(&*a.str(0, "with")?)),
            "ends" => V::Bool(s.ends_with(&*a.str(0, "with")?)),
            _ => return a.err(format!("a string has no method `{n}`")),
        }),
        o => a.err(format!("{} has no method `{n}`", o.kind())),
    }
}
