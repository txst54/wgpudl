//! Skinned models from Collada files: a mesh bound to a skeleton that can be posed, plus bone picking.
//! The loader follows three.js step by step (in f64), so vertices and joints agree with web viewers bit for bit.
use crate::geo::Mesh;
use crate::lang::R;
use crate::math::*;
use crate::value::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

type D4 = [f64; 16];
const I: D4 = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.];
fn mul(a: &D4, b: &D4) -> D4 {
    std::array::from_fn(|k| {
        let (c, r) = (k / 4, k % 4);
        a[r] * b[c * 4] + a[4 + r] * b[c * 4 + 1] + a[8 + r] * b[c * 4 + 2] + a[12 + r] * b[c * 4 + 3]
    })
}
fn transposed(a: &[f64]) -> D4 {
    std::array::from_fn(|k| a.get((k % 4) * 4 + k / 4).copied().unwrap_or(I[k]))
}
fn compose(p: [f64; 3], q: [f64; 4], s: [f64; 3]) -> D4 {
    let [x, y, z, w] = q;
    let (x2, y2, z2) = (x + x, y + y, z + z);
    let (xx, xy, xz, yy, yz, zz, wx, wy, wz) = (x * x2, x * y2, x * z2, y * y2, y * z2, z * z2, w * x2, w * y2, w * z2);
    [
        (1. - (yy + zz)) * s[0],
        (xy + wz) * s[0],
        (xz - wy) * s[0],
        0.,
        (xy - wz) * s[1],
        (1. - (xx + zz)) * s[1],
        (yz + wx) * s[1],
        0.,
        (xz + wy) * s[2],
        (yz - wx) * s[2],
        (1. - (xx + yy)) * s[2],
        0.,
        p[0],
        p[1],
        p[2],
        1.,
    ]
}
fn decompose(m: &D4) -> ([f64; 3], [f64; 4], [f64; 3]) {
    let l = |i: usize| (m[i] * m[i] + m[i + 1] * m[i + 1] + m[i + 2] * m[i + 2]).sqrt();
    let det =
        m[0] * (m[5] * m[10] - m[6] * m[9]) - m[4] * (m[1] * m[10] - m[2] * m[9]) + m[8] * (m[1] * m[6] - m[2] * m[5]);
    let s = [if det < 0.0 { -l(0) } else { l(0) }, l(4), l(8)];
    let i = s.map(|x| 1.0 / x);
    let (m11, m21, m31, m12, m22, m32, m13, m23, m33) = (
        m[0] * i[0],
        m[1] * i[0],
        m[2] * i[0],
        m[4] * i[1],
        m[5] * i[1],
        m[6] * i[1],
        m[8] * i[2],
        m[9] * i[2],
        m[10] * i[2],
    );
    let t = m11 + m22 + m33;
    let q = if t > 0.0 {
        let s = 0.5 / (t + 1.0).sqrt();
        [(m32 - m23) * s, (m13 - m31) * s, (m21 - m12) * s, 0.25 / s]
    } else if m11 > m22 && m11 > m33 {
        let s = 2.0 * (1.0 + m11 - m22 - m33).sqrt();
        [0.25 * s, (m12 + m21) / s, (m13 + m31) / s, (m32 - m23) / s]
    } else if m22 > m33 {
        let s = 2.0 * (1.0 + m22 - m11 - m33).sqrt();
        [(m12 + m21) / s, 0.25 * s, (m23 + m32) / s, (m13 - m31) / s]
    } else {
        let s = 2.0 * (1.0 + m33 - m11 - m22).sqrt();
        [(m13 + m31) / s, (m23 + m32) / s, 0.25 * s, (m21 - m12) / s]
    };
    ([m[12], m[13], m[14]], q, s)
}
fn qmuld(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [
        a[0] * b[3] + a[3] * b[0] + a[1] * b[2] - a[2] * b[1],
        a[1] * b[3] + a[3] * b[1] + a[2] * b[0] - a[0] * b[2],
        a[2] * b[3] + a[3] * b[2] + a[0] * b[1] - a[1] * b[0],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}
/// XYZ Euler angles of a rotation.
fn euler(q: [f64; 4]) -> [f64; 3] {
    let m = compose([0.; 3], q, [1.; 3]);
    let y = m[8].clamp(-1.0, 1.0).asin();
    if m[8].abs() < 0.9999999 {
        [(-m[9]).atan2(m[10]), y, (-m[4]).atan2(m[0])]
    } else {
        [m[6].atan2(m[5]), y, 0.0]
    }
}

// ---------------------------------------------------------------- Collada

type Xml<'a> = roxmltree::Node<'a, 'a>;
struct Source {
    data: Vec<f64>,
    names: Vec<String>,
    stride: usize,
}
#[derive(Default)]
struct Node {
    name: String,
    bone: bool,
    mesh: Option<Skinned>,
    pos: [f64; 3],
    rot: [f64; 4],
    scale: [f64; 3],
    parent: Option<usize>,
    kids: Vec<usize>,
    world: D4,
}
#[derive(Clone)]
struct Skinned {
    geometry: Rc<HashMap<&'static str, (usize, Vec<f32>)>>,
    joints: Vec<usize>,
    bind: D4,
}

fn floats(n: Xml) -> Vec<f64> {
    n.text().unwrap_or("").split_whitespace().map(|x| x.parse().unwrap_or(f64::NAN)).collect()
}
fn ints(n: Xml) -> Vec<usize> {
    n.text().unwrap_or("").split_whitespace().map(|x| x.parse().unwrap_or(0)).collect()
}
fn kid<'a>(n: Xml<'a>, t: &str) -> Option<Xml<'a>> {
    n.children().find(|c| c.has_tag_name(t) || c.tag_name().name() == t)
}
fn kids<'a>(n: Xml<'a>, t: &'a str) -> impl Iterator<Item = Xml<'a>> {
    n.children().filter(move |c| c.tag_name().name() == t)
}
fn at<'a>(n: Xml<'a>, a: &str) -> &'a str {
    n.attribute(a).unwrap_or("").trim_start_matches('#')
}
fn sources(n: Xml) -> HashMap<String, Source> {
    kids(n, "source")
        .map(|s| {
            (
                at(s, "id").to_string(),
                Source {
                    data: kid(s, "float_array").map_or(vec![], floats),
                    names: kid(s, "Name_array")
                        .or(kid(s, "IDREF_array"))
                        .map_or(vec![], |n| n.text().unwrap_or("").split_whitespace().map(String::from).collect()),
                    stride: s
                        .descendants()
                        .find(|x| x.tag_name().name() == "accessor")
                        .and_then(|a| a.attribute("stride")?.parse().ok())
                        .unwrap_or(3),
                },
            )
        })
        .collect()
}

struct Scene<'a> {
    doc: &'a roxmltree::Document<'a>,
    nodes: Vec<Node>,
    built: HashMap<roxmltree::NodeId, usize>,
}
impl<'a> Scene<'a> {
    fn id(&self, tag: &str, id: &str) -> Option<Xml<'a>> {
        let d: &'a roxmltree::Document<'a> = self.doc;
        d.descendants().find(|n| n.tag_name().name() == tag && n.attribute("id") == Some(id))
    }

    fn node(&mut self, x: Xml<'a>) -> Result<usize, String> {
        if let Some(i) = self.built.get(&x.id()) {
            return Ok(*i);
        }
        let mut m = I;
        for c in x.children() {
            let v = floats(c);
            match c.tag_name().name() {
                "matrix" => m = mul(&m, &transposed(&v)),
                "translate" => m = mul(&m, &[1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., v[0], v[1], v[2], 1.]),
                "rotate" => {
                    let (a, x, y, z) = (v[3] * (std::f64::consts::PI / 180.0), v[0], v[1], v[2]);
                    let (c, s) = (a.cos(), a.sin());
                    let t = 1.0 - c;
                    let (tx, ty) = (t * x, t * y);
                    m = mul(
                        &m,
                        &[
                            tx * x + c,
                            tx * y + s * z,
                            tx * z - s * y,
                            0.,
                            tx * y - s * z,
                            ty * y + c,
                            ty * z + s * x,
                            0.,
                            tx * z + s * y,
                            ty * z - s * x,
                            t * z * z + c,
                            0.,
                            0.,
                            0.,
                            0.,
                            1.,
                        ],
                    );
                }
                "scale" => {
                    for k in 0..3 {
                        for r in 0..4 {
                            m[k * 4 + r] *= v[k]
                        }
                    }
                }
                _ => {}
            }
        }
        let mut parts = vec![];
        for c in kids(x, "node") {
            parts.push(self.node(c)?)
        }
        let childless = parts.is_empty();
        for c in kids(x, "instance_controller") {
            let s = self.skinned(c)?;
            self.nodes.push(Node { mesh: Some(s), ..Node::default() });
            parts.push(self.nodes.len() - 1)
        }
        for _ in kids(x, "instance_geometry").chain(kids(x, "instance_camera")).chain(kids(x, "instance_light")) {
            self.nodes.push(Node::default());
            parts.push(self.nodes.len() - 1)
        }
        let bone = x.attribute("type") == Some("JOINT");
        let i = if childless && parts.len() == 1 {
            parts[0]
        } else {
            self.nodes.push(Node { bone, kids: parts.clone(), ..Node::default() });
            let i = self.nodes.len() - 1;
            for p in parts {
                self.nodes[p].parent = Some(i)
            }
            i
        };
        let (pos, rot, scale) = decompose(&m);
        let n = &mut self.nodes[i];
        (n.pos, n.rot, n.scale) = (pos, rot, scale);
        n.name = (if bone { x.attribute("sid") } else { x.attribute("name") }).unwrap_or("").into();
        self.built.insert(x.id(), i);
        Ok(i)
    }

    fn skinned(&mut self, inst: Xml<'a>) -> Result<Skinned, String> {
        let c = self.id("controller", at(inst, "url")).ok_or("missing controller")?;
        let skin = kid(c, "skin").ok_or("only skin controllers are supported")?;
        let src = sources(skin);
        let w = kid(skin, "vertex_weights").ok_or("no vertex_weights")?;
        let input = |n: Xml<'a>, s: &str| kids(n, "input").find(|i| i.attribute("semantic") == Some(s));
        let off = |n: Xml| n.attribute("offset").and_then(|x| x.parse::<usize>().ok()).unwrap_or(0);
        let (ji, wi) = (input(w, "JOINT").ok_or("no JOINT input")?, input(w, "WEIGHT").ok_or("no WEIGHT input")?);
        let (vc, v) = (kid(w, "vcount").map_or(vec![], ints), kid(w, "v").map_or(vec![], ints));
        let weights = &src.get(at(wi, "source")).ok_or("no weights")?.data;
        // the four strongest joints of each vertex
        let (mut si, mut sw) = (vec![], vec![]);
        let mut p = 0;
        for n in vc {
            let mut j: Vec<(usize, f64)> =
                (0..n).map(|k| (v[p + k * 2 + off(ji)], weights[v[p + k * 2 + off(wi)]])).collect();
            p += n * 2;
            j.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            for k in 0..4 {
                let (i, w) = j.get(k).copied().unwrap_or((0, 0.0));
                si.push(i as f64);
                sw.push(w)
            }
        }
        let geometry = geometry(self.id("geometry", at(skin, "source")).ok_or("missing geometry")?, Some((si, sw)))?;
        let names = &src
            .get(at(input(kid(skin, "joints").ok_or("no joints")?, "JOINT").ok_or("no joints")?, "source"))
            .ok_or("no joint names")?
            .names;

        // joints in the controller's order, then any others in the hierarchy
        let mut found = vec![];
        for s in kids(inst, "skeleton") {
            let id = s.text().unwrap_or("").trim().trim_start_matches('#').to_string();
            let roots: Vec<Xml> = match self.id("node", &id) {
                Some(n) => vec![n],
                None => self
                    .id("visual_scene", &id)
                    .map_or(vec![], |v| kids(v, "node").filter(|n| n.attribute("type") == Some("JOINT")).collect()),
            };
            for r in roots {
                let r = self.node(r)?;
                let mut st = vec![r];
                while let Some(i) = st.pop() {
                    if self.nodes[i].bone {
                        found.push(i)
                    }
                    st.extend(self.nodes[i].kids.iter().rev())
                }
            }
        }
        let mut joints: Vec<usize> =
            names.iter().filter_map(|n| found.iter().copied().find(|i| self.nodes[*i].name == *n)).collect();
        for f in found {
            if !joints.contains(&f) {
                joints.push(f)
            }
        }
        let bind = kid(skin, "bind_shape_matrix").map_or(I, |m| transposed(&floats(m)));
        Ok(Skinned { geometry: Rc::new(geometry), joints, bind })
    }
}

/// Unindexed triangles of a `<geometry>`: attribute name -> (components, values).
fn geometry(g: Xml, skin: Option<(Vec<f64>, Vec<f64>)>) -> Result<HashMap<&'static str, (usize, Vec<f32>)>, String> {
    let mesh = kid(g, "mesh").ok_or("geometry without a mesh")?;
    let src = sources(mesh);
    let verts: Vec<(&str, &str)> = kid(mesh, "vertices")
        .map_or(vec![], |v| kids(v, "input").map(|i| (at(i, "semantic"), at(i, "source"))).collect());
    let mut out: HashMap<&'static str, (usize, Vec<f32>)> = HashMap::new();
    let first = mesh
        .children()
        .find(|c| matches!(c.tag_name().name(), "triangles" | "polylist"))
        .ok_or("no triangles")?
        .tag_name()
        .name();
    let prims: Vec<Xml> = kids(mesh, first).collect();
    let some_uv = prims.iter().any(|p| kids(*p, "input").any(|i| at(i, "semantic") == "TEXCOORD"));
    for p in prims {
        let inputs: Vec<(String, &str, usize)> = kids(p, "input")
            .map(|i| {
                let set: u32 = i.attribute("set").and_then(|s| s.parse().ok()).unwrap_or(0);
                (
                    if set > 0 { format!("{}{set}", at(i, "semantic")) } else { at(i, "semantic").into() },
                    at(i, "source"),
                    i.attribute("offset").and_then(|x| x.parse().ok()).unwrap_or(0),
                )
            })
            .collect();
        let stride = inputs.iter().map(|i| i.2 + 1).max().unwrap_or(1);
        let ix = kid(p, "p").map_or(vec![], ints);
        let mut corners = vec![];
        match kid(p, "vcount").map(ints) {
            None => corners.extend((0..ix.len()).step_by(stride)),
            Some(vc) => {
                let mut b = 0;
                for n in vc {
                    let c = |k: usize| b + k * stride;
                    if n == 4 {
                        corners.extend([c(0), c(1), c(3), c(1), c(2), c(3)])
                    } else {
                        for k in 1..n - 1 {
                            corners.extend([c(0), c(k), c(k + 1)])
                        }
                    }
                    b += n * stride
                }
            }
        }
        let mut put = |name: &'static str, data: &[f64], n: usize, offset: usize| {
            let o = out.entry(name).or_insert((n, vec![]));
            for c in &corners {
                let i = ix[c + offset] * n;
                o.1.extend((i..i + n).map(|k| data.get(k).copied().unwrap_or(0.0) as f32))
            }
        };
        for (name, id, offset) in &inputs {
            let list: Vec<(&str, &str)> = if name == "VERTEX" { verts.clone() } else { vec![(name, *id)] };
            for (sem, id) in list {
                let Some(s) = src.get(id) else { continue };
                match sem {
                    "POSITION" => {
                        put("pos", &s.data, s.stride, *offset);
                        if let Some((i, w)) = &skin {
                            put("skinIndices", i, 4, *offset);
                            put("skinWeights", w, 4, *offset)
                        }
                    }
                    "NORMAL" => put("normal", &s.data, s.stride, *offset),
                    "TEXCOORD" => put("uv", &s.data, s.stride, *offset),
                    "COLOR" => put("color", &s.data, s.stride, *offset),
                    _ => {}
                }
            }
        }
        if some_uv && !inputs.iter().any(|i| i.0 == "TEXCOORD") {
            out.entry("uv").or_insert((2, vec![])).1.extend(vec![0.0; corners.len() * 2])
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------- the rig

struct Bone {
    parent: Option<usize>,
    kids: Vec<usize>,
    pos: V3,
    end: V3,
    rot: Q,
    /** local rotation: the pose */
    r: M3,
    /** offset from the parent joint */
    t: M4,
    /** joint to tip */
    tip: M4,
    world: M4,
}
pub struct Rig {
    mesh: V,
    skeleton: V,
    bones: RefCell<Vec<Bone>>,
}

pub fn load(src: &str) -> Result<V, String> {
    let doc = roxmltree::Document::parse(src).map_err(|e| e.to_string())?;
    let root = doc.root_element();
    let mut s = Scene { doc: &doc, nodes: vec![], built: HashMap::new() };
    let scene = kid(root, "scene")
        .and_then(|x| kid(x, "instance_visual_scene"))
        .and_then(|i| s.id("visual_scene", at(i, "url")))
        .ok_or("no scene in this file")?;
    let mut top = vec![];
    for n in kids(scene, "node") {
        top.push(s.node(n)?)
    }
    let asset = kid(root, "asset");
    let unit =
        asset.and_then(|a| kid(a, "unit")).and_then(|u| u.attribute("meter")?.parse::<f64>().ok()).unwrap_or(1.0);
    let zup = asset.and_then(|a| kid(a, "up_axis")).is_some_and(|u| u.text() == Some("Z_UP"));
    let (h, rx) = (-std::f64::consts::PI / 4.0, if zup { -std::f64::consts::PI / 2.0 } else { 0.0 });
    let rot = if zup { [h.sin(), 0.0, 0.0, h.cos()] } else { [0., 0., 0., 1.] };
    let mut st: Vec<(usize, D4)> = top.iter().rev().map(|i| (*i, compose([0.; 3], rot, [unit; 3]))).collect();
    while let Some((i, w)) = st.pop() {
        let n = &mut s.nodes[i];
        n.world = mul(&w, &compose(n.pos, n.rot, n.scale));
        let w = n.world;
        st.extend(n.kids.iter().map(|k| (*k, w)))
    }

    // the first skinned mesh, turned by its ancestors' Euler angles
    fn find(s: &mut Scene, list: &[usize], e: [f64; 3]) -> Option<(usize, [f64; 3])> {
        for &i in list {
            for k in 0..3 {
                let mut q = [0., 0., 0., (e[k] / 2.0).cos()];
                q[k] = (e[k] / 2.0).sin();
                s.nodes[i].rot = qmuld(s.nodes[i].rot, q)
            }
            let e = euler(s.nodes[i].rot);
            if s.nodes[i].mesh.is_some() {
                return Some((i, e));
            }
            let kids = s.nodes[i].kids.clone();
            if let Some(r) = find(s, &kids, e) {
                return Some(r);
            }
        }
        None
    }
    let (m, e) = find(&mut s, &top, [rx, 0.0, 0.0]).ok_or("no skinned mesh in this file")?;
    let skinned = s.nodes[m].mesh.clone().unwrap();
    let f = |m: &D4| -> M4 { m.map(|x| x as f32) };
    let turn = rotate4(&rotate4(&rotate4(&ID4, e[0], [1., 0., 0.]), e[1], [0., 1., 0.]), e[2], [0., 0., 1.]);
    let world = mul4(&turn, &f(&skinned.bind));

    let ids = &skinned.joints;
    let mut bones: Vec<Bone> = ids
        .iter()
        .map(|&i| {
            let n = &s.nodes[i];
            let find = |x: &usize| ids.iter().position(|j| j == x);
            let kids: Vec<usize> = n.kids.iter().filter_map(find).collect();
            let w = f(&n.world);
            let tip = kids.first().map_or(1.0, |k| s.nodes[ids[*k]].pos[1]) as f32;
            Bone {
                parent: n.parent.as_ref().and_then(find),
                pos: mul4p(&w, [0.; 3]),
                end: mul4p(&w, [0., tip, 0.]),
                kids,
                rot: [0., 0., 0., 1.],
                r: ID3,
                t: ID4,
                tip: ID4,
                world: ID4,
            }
        })
        .collect();
    for i in 0..bones.len() {
        let b = &bones[i];
        (bones[i].t, bones[i].tip) =
            (translation(b.parent.map_or(b.pos, |p| sub(b.pos, bones[p].pos))), translation(sub(b.end, b.pos)));
    }
    let mut st: Vec<usize> = (0..bones.len()).filter(|i| bones[*i].parent.is_none()).collect();
    while let Some(i) = st.pop() {
        let b = &bones[i];
        let w = b.parent.map_or(b.t, |p| mul4(&bones[p].world, &b.t));
        bones[i].world = w;
        st.extend(&bones[i].kids)
    }

    let g = &skinned.geometry;
    let get = |n: &str| g.get(n).map_or(&[][..], |x| &x.1[..]);
    let tri = |v: &[f32], f: &dyn Fn(V3) -> V3| -> Vec<f32> {
        v.chunks_exact(3).flat_map(|p| f([p[0], p[1], p[2]])).collect()
    };
    let pos = tri(get("pos"), &|p| mul4p(&world, p));
    let normal = tri(get("normal"), &|p| mul4d(&world, p));
    let count = pos.len() / 3;
    let weights: Vec<f32> = get("skinWeights")
        .chunks_exact(4)
        .flat_map(|w| {
            let k = 1.0 / w.iter().map(|x| (*x as f64).abs()).sum::<f64>();
            if k.is_infinite() {
                [1., 0., 0., 0.]
            } else {
                std::array::from_fn(|i| (w[i] as f64 * k) as f32)
            }
        })
        .collect();
    let index = get("skinIndices").to_vec();
    // each vertex relative to each of its four joints
    let rel = |k: usize| -> Vec<f32> {
        (0..count)
            .flat_map(|i| sub([pos[i * 3], pos[i * 3 + 1], pos[i * 3 + 2]], bones[index[i * 4 + k] as usize].pos))
            .collect()
    };
    let uv = if g.contains_key("uv") { get("uv").to_vec() } else { vec![0.0; count * 2] };
    let mut attrs =
        vec![("normal", Items::Vecs(3, normal)), ("uv", Items::Vecs(g.get("uv").map_or(2, |u| u.0 as u8), uv))];
    for (k, n) in ["v0", "v1", "v2", "v3"].into_iter().enumerate() {
        attrs.push((n, Items::Vecs(3, rel(k))))
    }
    attrs.extend([
        ("pos", Items::Vecs(3, pos)),
        ("skinIndices", Items::Vecs(4, index)),
        ("skinWeights", Items::Vecs(4, weights)),
    ]);
    let mut lines = Mesh::new(
        vec![
            ("pos", Items::Vecs(3, bones.iter().flat_map(|b| [[0.; 3], sub(b.end, b.pos)].concat()).collect())),
            ("boneIndex", Items::Nums((0..bones.len() * 2).map(|i| (i / 2) as f64).collect())),
        ],
        None,
    );
    lines.topology = "lines";
    Ok(V::native(Rig {
        mesh: V::native(Mesh::new(attrs, None)),
        skeleton: V::native(lines),
        bones: RefCell::new(bones),
    }))
}

impl Rig {
    /// Recompute world transforms below a joint.
    fn settle(b: &mut [Bone], from: usize) {
        let mut st = vec![from];
        while let Some(i) = st.pop() {
            let local = mul4(&b[i].t, &m4_of(&b[i].r));
            let w = b[i].parent.map_or(local, |p| mul4(&b[p].world, &local));
            let x = &mut b[i];
            (x.world, x.rot, x.pos, x.end) =
                (w, m3_quat(&m3_of(&w)), mul4p(&w, [0.; 3]), mul4p(&mul4(&w, &x.tip), [0.; 3]));
            st.extend(b[i].kids.clone());
        }
    }
    /// Distance along a ray to a bone, seen as a cylinder.
    fn hit(b: &Bone, o: V3, d: V3, r: f64) -> Option<f64> {
        let dir = sub(b.end, b.pos);
        let l = len(dir);
        let a = dot([0., 0., 1.], norm(dir)).acos();
        let turn = if a.abs() < 1e-6 {
            ID4
        } else if (a - std::f64::consts::PI).abs() < 1e-6 {
            scaling([1., 1., -1.])
        } else {
            rotate4(&ID4, a, norm(cross(dir, [0., 0., 1.])))
        };
        let m = mul4(&scaling([1., 1., (1.0 / l) as f32]), &mul4(&turn, &translation(b.pos.map(|x| -x))));
        let (o, d) = (mul4p(&m, o).map(|x| x as f64), mul4d(&m, d).map(|x| x as f64));
        let (a, h, c) =
            (d[0] * d[0] + d[1] * d[1], 2.0 * (o[0] * d[0] + o[1] * d[1]), o[0] * o[0] + o[1] * o[1] - r * r);
        let q = h * h - 4.0 * a * c;
        let t = (-h - q.sqrt()) / (2.0 * a);
        (q >= 0.0 && t >= 0.0 && (0.0..=1.0).contains(&(d[2] * t + o[2]))).then_some(t)
    }
}

impl Native for Rig {
    fn kind(&self) -> &'static str {
        "rig"
    }
    fn get(&self, n: &str) -> Option<V> {
        let b = self.bones.borrow();
        let v3 = |f: fn(&Bone) -> V3| V::vecs(3, b.iter().flat_map(f).collect());
        Some(match n {
            "mesh" => self.mesh.clone(),
            "skeleton" => self.skeleton.clone(),
            "count" => V::Num(b.len() as f64),
            "position" => v3(|b| b.pos),
            "endpoint" => v3(|b| b.end),
            "rotation" => V::vecs(4, b.iter().flat_map(|b| b.rot).collect()),
            "parent" => V::nums(b.iter().map(|b| b.parent.map_or(-1.0, |p| p as f64)).collect()),
            "pose" => V::list(b.iter().map(|b| V::m3(b.r)).collect()),
            _ => return None,
        })
    }
    fn set(&self, n: &str, v: V) -> bool {
        let (true, V::List(l)) = (n == "pose", &v) else { return false };
        let mut b = self.bones.borrow_mut();
        for (b, v) in b.iter_mut().zip(l.data.borrow().iter()) {
            b.r = match &v {
                V::Mat(m) => match &**m {
                    Mat::M3(m) => *m,
                    Mat::M4(m) => m3_of(m),
                },
                V::Quat(q) | V::Vec(4, q) => quat_m3(*q),
                _ => return false,
            }
        }
        for i in 0..b.len() {
            if b[i].parent.is_none() {
                Rig::settle(&mut b, i)
            }
        }
        true
    }
    fn call(&self, n: &str, a: &CallArgs) -> Option<R<V>> {
        Some((|| match n {
            // turn one joint about its own position, in its parent's frame
            "rotate" => {
                let V::Quat(q) = a.want(1, "by")? else { return a.err("`by` should be a quaternion") };
                let (i, mut b) = (a.num(0, "bone")? as usize, self.bones.borrow_mut());
                if i >= b.len() {
                    return a.err("no such bone");
                }
                b[i].r = mul3(&quat_m3(*q), &b[i].r);
                Rig::settle(&mut b, i);
                Ok(V::Nil)
            }
            // the nearest bone a ray passes within `radius` of, or -1
            "pick" => {
                let (o, d, r) = (a.v3(0, "from")?, a.v3(1, "dir")?, a.num_or(2, "radius", 0.05)?);
                let mut best = (f64::INFINITY, -1.0);
                for (i, b) in self.bones.borrow().iter().enumerate() {
                    if let Some(t) = Rig::hit(b, o, d, r) {
                        if t < best.0 {
                            best = (t, i as f64)
                        }
                    }
                }
                Ok(V::Num(best.1))
            }
            _ => a.err(format!("a rig has no method `{n}`")),
        })())
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
