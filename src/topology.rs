//! Indexed triangle meshes and their one-ring connectivity.
use crate::{geo::Mesh, lang::R, value::*};
use std::collections::HashMap;

/// A square in the xz plane with n vertices on each side, wound facing -y.
pub fn grid(a: &CallArgs) -> R<V> {
    let n = a.num(0, "n")?;
    if !(2.0..=2048.0).contains(&n) || n.fract() != 0.0 {
        return a.err("grid side must be a whole number from 2 to 2048");
    }
    let n = n as usize;
    let center = a.v3_or(1, "center", [0.; 3])?;
    let half = a.num_or(2, "size", 1.)? as f32 * 0.5;
    let mut pos = Vec::with_capacity(3 * n * n);
    let mut uv = Vec::with_capacity(2 * n * n);
    let mut indices = Vec::with_capacity(6 * (n - 1) * (n - 1));
    for row in 0..n {
        for col in 0..n {
            let u = col as f32 / (n - 1) as f32;
            let v = row as f32 / (n - 1) as f32;
            uv.extend([u, v]);
            pos.extend([center[0] + (u * 2. - 1.) * half, center[1], center[2] + (v * 2. - 1.) * half]);
            if row + 1 < n && col + 1 < n {
                let i = row * n + col;
                indices.extend([i, i + 1, i + n + 1, i, i + n + 1, i + n].map(|j| j as f64));
            }
        }
    }
    Ok(V::native(Mesh::new(vec![("pos", Items::Vecs(3, pos)), ("uv", Items::Vecs(2, uv))], Some(indices))))
}

/// Edges and opposite-vertex pairs carry their initial lengths in z.
/// First face traversal defines edge order, including for the interior edges.
pub fn build(a: &CallArgs) -> R<V> {
    let Some(mesh) = a.want(0, "mesh")?.downcast::<Mesh>() else {
        return a.err("topology expects a mesh");
    };
    let (Some(V::List(pos)), Some(index)) = (mesh.attr("pos"), mesh.index.borrow().clone()) else {
        return a.err("topology needs indexed positions");
    };
    let (pos, index) = (pos.data.borrow(), index.data.borrow());
    let Items::Nums(indices) = &*index else {
        return a.err("expected numeric indices");
    };
    if mesh.topology != "triangles" || indices.len() % 3 != 0 {
        return a.err("expected a triangle mesh");
    }
    if indices.iter().any(|&v| v.fract() != 0. || v < 0. || v >= pos.len() as f64) {
        return a.err("triangle vertex index out of range");
    }
    let Some(points) = pos.iter().map(|p| p.v3()).collect::<Option<Vec<_>>>() else {
        return a.err("expected 3D positions");
    };
    let mut neighbors = vec![vec![]; pos.len()];
    let mut normals = vec![[0f32; 3]; pos.len()];
    let mut seen = HashMap::new();
    let mut order = Vec::new();
    // Keep only the two opposite vertices. A non-manifold edge has no unique opposite pair.
    let mut sides: Vec<[usize; 3]> = Vec::new();
    for tri in indices.chunks_exact(3) {
        let [p, q, r] = [tri[0], tri[1], tri[2]].map(|j| points[j as usize]);
        let u = crate::math::sub(q, p);
        let v = crate::math::sub(r, p);
        let n = unit([u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]]);
        for j in 0..3 {
            let (a, b, c) = (tri[j] as usize, tri[(j + 1) % 3] as usize, tri[(j + 2) % 3] as usize);
            // Weight each incident unit normal by the angle at this vertex.
            let u = crate::math::sub(points[b], points[a]);
            let v = crate::math::sub(points[c], points[a]);
            let denom = dot(u, u).sqrt() * dot(v, v).sqrt();
            if denom > 1e-12 {
                let angle = (dot(u, v) / denom).clamp(-1., 1.).acos();
                for k in 0..3 {
                    normals[a][k] += angle * n[k];
                }
            }
            let key = (a.min(b), a.max(b));
            let ix = *seen.entry(key).or_insert_with(|| {
                neighbors[a].push(b as f64);
                neighbors[b].push(a as f64);
                order.push(key);
                sides.push([usize::MAX, usize::MAX, 0]);
                order.len() - 1
            });
            let side = &mut sides[ix];
            if side[2] == 0 {
                side[usize::from(a < b)] = c;
            } else if side[2] == 1 {
                side[usize::from(side[0] != usize::MAX)] = c;
            }
            side[2] += 1;
        }
    }
    let pair = |(i, j): (usize, usize)| {
        let [x, y, z] = crate::math::sub(points[i], points[j]);
        [i as f32, j as f32, (x * x + y * y + z * z).sqrt()]
    };
    let edges: Vec<f32> = order.into_iter().flat_map(pair).collect();
    let mean = edges.iter().skip(2).step_by(3).sum::<f32>() / (edges.len() / 3).max(1) as f32;
    let opposite = sides.into_iter().filter(|s| s[2] == 2).flat_map(|[c, d, _]| pair((c, d))).collect();
    Ok(V::map(vec![
        ("faces", V::vecs(3, indices.iter().map(|&x| x as f32).collect())),
        ("edges", V::vecs(3, edges)),
        ("normals", V::vecs(3, normals.into_iter().flat_map(unit).collect())),
        ("opposite", V::vecs(3, opposite)),
        ("neighbors", V::list(neighbors.into_iter().map(V::nums).collect())),
        ("meanLength", V::Num(mean as f64)),
    ]))
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = dot(v, v).sqrt();
    if l > 1e-8 {
        v.map(|x| x / l)
    } else {
        [0., 0., 1.]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtins::args;
    #[test]
    fn quad_connectivity() {
        let mesh = grid(&args([V::Num(2.)])).unwrap();
        let V::Map(m) = build(&args([mesh])).unwrap() else { panic!() };
        assert_eq!(m.get_str("faces").unwrap(), V::vecs(3, vec![0., 1., 3., 0., 3., 2.]));
        assert_eq!(m.get_str("opposite").unwrap(), V::vecs(3, vec![1., 2., 2f32.sqrt()]));
        let V::List(edges) = m.get_str("edges").unwrap() else { panic!() };
        assert_eq!(edges.data.borrow().len(), 5);
        let V::List(nb) = m.get_str("neighbors").unwrap() else { panic!() };
        assert_eq!(nb.data.borrow().get(1), V::nums(vec![0., 3.]));
    }
}
