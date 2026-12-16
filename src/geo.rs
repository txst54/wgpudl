//! Meshes: named attribute lists, an optional index list and a topology.
use crate::lang::R;
use crate::math::*;
use crate::value::*;
use std::cell::RefCell;
use std::rc::Rc;

pub struct Mesh {
    pub attrs: RefCell<Vec<(Rc<str>, V)>>,
    pub index: RefCell<Option<Rc<List>>>,
    pub topology: &'static str,
    pub screen: bool,
}

impl Mesh {
    pub fn new(attrs: Vec<(&str, Items)>, index: Option<Vec<f64>>) -> Mesh {
        let list = |i| V::List(Rc::new(List::new(i)));
        Mesh {
            attrs: RefCell::new(attrs.into_iter().map(|(n, i)| (n.into(), list(i))).collect()),
            index: RefCell::new(index.map(|i| Rc::new(List::new(Items::Nums(i))))),
            topology: "triangles",
            screen: false,
        }
    }
    /// Find an attribute by name: exactly, then loosely (`aVertPos` -> `pos`).
    pub fn attr(&self, name: &str) -> Option<V> {
        let a = self.attrs.borrow();
        a.iter()
            .find(|x| &*x.0 == name)
            .or_else(|| {
                let c = crate::canonical(name);
                a.iter().find(|x| crate::canonical(&x.0) == c)
            })
            .map(|x| x.1.clone())
    }
    pub fn count(&self) -> usize {
        if let Some(i) = &*self.index.borrow() {
            return i.data.borrow().len();
        }
        self.attrs
            .borrow()
            .iter()
            .find_map(|a| if let V::List(l) = &a.1 { Some(l.data.borrow().len()) } else { None })
            .unwrap_or(0)
    }
}

impl Native for Mesh {
    fn kind(&self) -> &'static str {
        "mesh"
    }
    fn get(&self, n: &str) -> Option<V> {
        match n {
            "index" => Some(self.index.borrow().clone().map_or(V::Nil, V::List)),
            "count" => Some(V::Num(self.count() as f64)),
            n => self.attr(n),
        }
    }
    fn set(&self, n: &str, v: V) -> bool {
        if n == "index" {
            let V::List(l) = v else { return false };
            *self.index.borrow_mut() = Some(l);
            return true;
        }
        let mut a = self.attrs.borrow_mut();
        match a.iter_mut().find(|x| &*x.0 == n) {
            Some(x) => x.1 = v,
            None => a.push((n.into(), v)),
        }
        true
    }
    fn mutable(&self) -> bool {
        false
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn size3(v: Option<&V>, d: f64) -> Option<[f64; 3]> {
    match v {
        None => Some([d; 3]),
        Some(V::Num(n)) => Some([*n; 3]),
        Some(V::Vec(3, c)) => Some([c[0] as f64, c[1] as f64, c[2] as f64]),
        _ => None,
    }
}

/// Unit-cube faces: corner signs in fan order, and the outward normal.
const FACES: [([[i8; 3]; 4], [f32; 3]); 6] = [
    ([[-1, -1, -1], [1, -1, -1], [1, 1, -1], [-1, 1, -1]], [0., 0., -1.]),
    ([[1, 1, 1], [1, -1, 1], [-1, -1, 1], [-1, 1, 1]], [0., 0., 1.]),
    ([[-1, -1, -1], [-1, -1, 1], [1, -1, 1], [1, -1, -1]], [0., -1., 0.]),
    ([[-1, 1, 1], [-1, 1, -1], [1, 1, -1], [1, 1, 1]], [0., 1., 0.]),
    ([[-1, -1, -1], [-1, 1, -1], [-1, 1, 1], [-1, -1, 1]], [-1., 0., 0.]),
    ([[1, -1, -1], [1, -1, 1], [1, 1, 1], [1, 1, -1]], [1., 0., 0.]),
];
/// Texture coordinates matching `FACES`.
const UVS: [[[f32; 2]; 4]; 6] = [
    [[1., 1.], [0., 1.], [0., 0.], [1., 0.]],
    [[0., 0.], [0., 1.], [1., 1.], [1., 0.]],
    [[0., 0.], [0., 1.], [1., 1.], [1., 0.]],
    [[0., 1.], [0., 0.], [1., 0.], [1., 1.]],
    [[1., 1.], [1., 0.], [0., 0.], [0., 1.]],
    [[1., 1.], [0., 1.], [0., 0.], [1., 0.]],
];

pub fn cuboid(a: &CallArgs) -> R<V> {
    let c = a.v3_or(0, "center", [0.0; 3])?;
    let Some(s) = size3(a.get(1, "size"), 1.0) else { return a.err("`size` should be a number or vec3") };
    let skip: Vec<V3> = match a.get(2, "skip") {
        Some(V::List(l)) => l.data.borrow().iter().filter_map(|v| v.v3()).collect(),
        _ => vec![],
    };
    let (mut pos, mut normal, mut uv, mut ix) = (vec![], vec![], vec![], vec![]);
    for (f, (corners, n)) in FACES.iter().enumerate() {
        if skip.contains(n) {
            continue;
        }
        let b = (pos.len() / 3) as f64;
        for (k, p) in corners.iter().enumerate() {
            pos.extend((0..3).map(|i| (c[i] as f64 + p[i] as f64 * (s[i] / 2.0)) as f32));
            normal.extend([n[0], n[1], n[2], 0.0]);
            uv.extend(UVS[f][k]);
        }
        ix.extend([b, b + 2.0, b + 1.0, b, b + 3.0, b + 2.0]);
    }
    Ok(V::native(Mesh::new(
        vec![("pos", Items::Vecs(3, pos)), ("normal", Items::Vecs(4, normal)), ("uv", Items::Vecs(2, uv))],
        Some(ix),
    )))
}

/// A horizontal square facing up.
pub fn plane(a: &CallArgs) -> R<V> {
    let (c, s) = (a.v3_or(0, "center", [0.0; 3])?, a.num_or(1, "size", 1.0)? / 2.0);
    let p = |x: f64, z: f64| [(c[0] as f64 + x * s) as f32, c[1], (c[2] as f64 + z * s) as f32];
    let pos = [p(-1., -1.), p(1., -1.), p(-1., 1.), p(1., 1.)].concat();
    Ok(V::native(Mesh::new(
        vec![
            ("pos", Items::Vecs(3, pos)),
            ("normal", Items::Vecs(4, [0., 1., 0., 0.].repeat(4))),
            ("uv", Items::Vecs(2, vec![0., 0., 1., 0., 0., 1., 1., 1.])),
        ],
        Some(vec![0., 2., 1., 2., 3., 1.]),
    )))
}

/// Two triangles covering clip space.
pub fn screen_quad() -> Mesh {
    let mut m = Mesh::new(
        vec![
            ("pos", Items::Vecs(2, vec![-1., -1., -1., 1., 1., -1., 1., 1.])),
            ("uv", Items::Vecs(2, vec![0., 0., 0., 1., 1., 0., 1., 1.])),
        ],
        Some(vec![0., 2., 1., 2., 3., 1.]),
    );
    m.screen = true;
    m
}

/// A subdivided octahedron: `detail` halvings of each edge.
pub fn sphere(a: &CallArgs) -> R<V> {
    let (c, r, n) =
        (a.v3_or(0, "center", [0.0; 3])?, a.num_or(1, "radius", 1.0)?, a.num_or(2, "detail", 4.0)? as usize);
    let mut v: Vec<V3> = vec![[1., 0., 0.], [-1., 0., 0.], [0., 1., 0.], [0., -1., 0.], [0., 0., 1.], [0., 0., -1.]];
    let mut f: Vec<[usize; 3]> =
        vec![[0, 2, 4], [2, 1, 4], [1, 3, 4], [3, 0, 4], [2, 0, 5], [1, 2, 5], [3, 1, 5], [0, 3, 5]];
    for _ in 0..n {
        let mut mid = std::collections::HashMap::new();
        let mut out = Vec::with_capacity(f.len() * 4);
        for t in &f {
            let mut m = |a: usize, b: usize| {
                *mid.entry((a.min(b), a.max(b))).or_insert_with(|| {
                    v.push(norm(add(v[a], v[b])));
                    v.len() - 1
                })
            };
            let (x, y, z) = (m(t[0], t[1]), m(t[1], t[2]), m(t[2], t[0]));
            out.extend([[t[0], x, z], [t[1], y, x], [t[2], z, y], [x, y, z]]);
        }
        f = out;
    }
    let pos = v.iter().flat_map(|p| add(c, scale(*p, r))).collect();
    let normal = v.iter().flat_map(|p| [p[0], p[1], p[2], 0.0]).collect();
    Ok(V::native(Mesh::new(
        vec![("pos", Items::Vecs(3, pos)), ("normal", Items::Vecs(4, normal))],
        Some(f.iter().flatten().map(|x| *x as f64).collect()),
    )))
}

/// `mesh(pos: [...], normal: [...], index: [...])`
pub fn custom(a: &CallArgs) -> R<V> {
    let topology = match a.get(99, "topology") {
        None => "triangles",
        Some(V::Str(s)) => match &**s {
            "triangles" => "triangles",
            "lines" => "lines",
            "points" => "points",
            "strip" => "strip",
            _ => return a.err("topology is \"triangles\", \"lines\", \"points\" or \"strip\""),
        },
        _ => return a.err("topology is a string"),
    };
    let mut m = Mesh::new(vec![], None);
    m.topology = topology;
    if let Some(p) = a.pos.first() {
        m.attrs.borrow_mut().push(("pos".into(), p.clone()))
    }
    for (n, v) in &a.named {
        if &**n != "topology" && !m.set(n, v.clone()) {
            return a.err(format!("`{n}` should be a list"));
        }
    }
    Ok(V::native(m))
}

/// Concatenate meshes that share the same attributes.
pub fn merge(a: &CallArgs) -> R<V> {
    let V::List(l) = a.want(0, "meshes")? else { return a.err("`merge` takes a list of meshes") };
    let l = l.data.borrow();
    let (mut attrs, mut index): (Vec<(Rc<str>, Items)>, Vec<f64>) = (vec![], vec![]);
    let mut base = 0.0;
    for v in l.iter() {
        let Some(m) = v.downcast::<Mesh>() else { return a.err(format!("`merge` takes meshes, found {}", v.kind())) };
        let mut n = 0;
        for (k, v) in m.attrs.borrow().iter() {
            let V::List(x) = v else { continue };
            let x = x.data.borrow();
            n = x.len();
            match attrs.iter_mut().find(|a| a.0 == *k) {
                Some(a) => a.1.extend(&x),
                None => attrs.push((k.clone(), x.copy())),
            }
        }
        match &*m.index.borrow() {
            Some(i) => index.extend(i.data.borrow().iter().map(|x| x.num().unwrap_or(0.0) + base)),
            None => index.extend((0..n).map(|i| i as f64 + base)),
        }
        base += n as f64;
    }
    let m = Mesh::new(vec![], Some(index));
    *m.attrs.borrow_mut() = attrs.into_iter().map(|(n, i)| (n, V::List(Rc::new(List::new(i))))).collect();
    Ok(V::native(m))
}

/// Wavefront OBJ: positions and triangulated faces.
pub fn obj(src: &str) -> V {
    let (mut pos, mut ix) = (vec![], vec![]);
    for l in src.lines() {
        let mut w = l.split_whitespace();
        match w.next() {
            Some("v") => pos.extend(w.take(3).map(|x| x.parse::<f32>().unwrap_or(0.0))),
            Some("f") => {
                let f: Vec<f64> = w
                    .filter_map(|x| x.split('/').next()?.parse::<i64>().ok())
                    .map(|i| if i < 0 { (pos.len() / 3) as i64 + i } else { i - 1 } as f64)
                    .collect();
                for k in 2..f.len() {
                    ix.extend([f[0], f[k - 1], f[k]])
                }
            }
            _ => {}
        }
    }
    V::native(Mesh::new(vec![("pos", Items::Vecs(3, pos))], Some(ix)))
}

/// `bvh(points)`: a tree of boxes over a list of triangles, flattened children first, for shaders that trace rays.
/// Gives `points`, `boxes` (low and high corner per node), `children`, `faces` (mesh, triangle; -1 in inner nodes) and `root`.
pub fn bvh(a: &CallArgs) -> R<V> {
    let v = match a.want(0, "points")? {
        V::List(l) => match &*l.data.borrow() {
            Items::Vecs(3, v) => v.clone(),
            _ => return a.err("`bvh` takes a list of points, three to a triangle"),
        },
        _ => return a.err("`bvh` takes a list of points, three to a triangle"),
    };
    type Box3 = [[f32; 3]; 2];
    struct Node {
        kids: [f64; 2],
        face: [f64; 2],
        b: Box3,
    }
    const PAD: f64 = 0.001f32 as f64;
    let join = |b: &[&Box3]| -> Box3 {
        [
            std::array::from_fn(|k| (b.iter().fold(f64::INFINITY, |m, x| m.min(x[0][k] as f64)) - PAD) as f32),
            std::array::from_fn(|k| (b.iter().fold(f64::NEG_INFINITY, |m, x| m.max(x[1][k] as f64)) + PAD) as f32),
        ]
    };
    let leaves: Vec<Box3> = v
        .chunks_exact(9)
        .map(|t| {
            let p = |i: usize| [t[i * 3], t[i * 3 + 1], t[i * 3 + 2]];
            join(&[&[p(0); 2], &[p(1); 2], &[p(2); 2]])
        })
        .collect();
    let mut all: Box3 = [[f32::INFINITY; 3], [f32::NEG_INFINITY; 3]];
    for b in &leaves {
        all = join(&[&all, b])
    }
    let spread = |x: f32| {
        [0x10001i32, 0x101, 0x11, 5]
            .iter()
            .zip([0xFF0000FFu32, 0x0F00F00F, 0xC30C30C3, 0x49249249])
            .fold(x.floor() as i32, |v, (m, k)| v.wrapping_mul(*m) & k as i32)
    };
    let morton = |p: [f32; 3]| {
        let c: [f32; 3] = std::array::from_fn(|k| {
            (((p[k] - all[0][k]) as f64 / (all[1][k] - all[0][k]) as f64) as f32 as f64 * 1023.0) as f32
        });
        spread(c[0]) << 2 | spread(c[1]) << 1 | spread(c[2])
    };
    // pair neighbours along a Morton curve, level by level
    enum Tree {
        Leaf(usize, Box3),
        Pair(std::boxed::Box<(Tree, Tree)>, Box3),
    }
    fn edge(t: &Tree) -> &Box3 {
        match t {
            Tree::Leaf(_, b) | Tree::Pair(_, b) => b,
        }
    }
    fn flat(t: &Tree, out: &mut Vec<Node>) -> f64 {
        let (kids, face) = match t {
            Tree::Leaf(i, _) => ([-1.0; 2], [0.0, *i as f64]),
            Tree::Pair(p, _) => {
                let l = flat(&p.0, out);
                ([l, flat(&p.1, out)], [-1.0; 2])
            }
        };
        out.push(Node { kids, face, b: *edge(t) });
        out.len() as f64 - 1.0
    }
    let mut level: Vec<_> = leaves.iter().enumerate().map(|(i, b)| (morton(b[0]), Tree::Leaf(i, *b))).collect();
    level.sort_by_key(|n| n.0);
    let mut level: Vec<Tree> = level.into_iter().map(|n| n.1).collect();
    while level.len() > 1 {
        let mut it = std::mem::take(&mut level).into_iter();
        while let Some(l) = it.next() {
            level.push(match it.next() {
                Some(r) => {
                    let b = join(&[edge(&l), edge(&r)]);
                    Tree::Pair(std::boxed::Box::new((l, r)), b)
                }
                None => l,
            })
        }
    }
    let mut out = vec![];
    let root = level.first().map_or(-1.0, |t| flat(t, &mut out));
    Ok(V::map(vec![
        ("points", a.want(0, "points")?.clone()),
        ("boxes", V::vecs(3, out.iter().flat_map(|n| n.b.concat()).collect())),
        ("children", V::nums(out.iter().flat_map(|n| n.kids).collect())),
        ("faces", V::nums(out.iter().flat_map(|n| n.face).collect())),
        ("root", V::Num(root)),
    ]))
}
