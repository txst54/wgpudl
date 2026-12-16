//! Column-major matrices and quaternions. Storage is f32, arithmetic f64: the same rounding as a
//! JavaScript maths library over Float32Array, so ported projects reproduce their matrices bit for bit.

pub type M4 = [f32; 16];
pub type M3 = [f32; 9];
pub type V3 = [f32; 3];
pub type Q = [f32; 4];

pub const ID4: M4 = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.];
pub const ID3: M3 = [1., 0., 0., 0., 1., 0., 0., 0., 1.];

fn d(x: f32) -> f64 {
    x as f64
}

pub fn dot(a: V3, b: V3) -> f64 {
    d(a[0]) * d(b[0]) + d(a[1]) * d(b[1]) + d(a[2]) * d(b[2])
}
pub fn len(a: V3) -> f64 {
    dot(a, a).sqrt()
}
pub fn cross(a: V3, b: V3) -> V3 {
    let f = |i: usize, j: usize| (d(a[i]) * d(b[j]) - d(a[j]) * d(b[i])) as f32;
    [f(1, 2), f(2, 0), f(0, 1)]
}
pub fn add(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| (d(a[i]) + d(b[i])) as f32)
}
pub fn sub(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| (d(a[i]) - d(b[i])) as f32)
}
pub fn scale(a: V3, s: f64) -> V3 {
    std::array::from_fn(|i| (d(a[i]) * s) as f32)
}
pub fn norm(a: V3) -> V3 {
    let l = len(a);
    if l == 1.0 || l == 0.0 {
        a
    } else {
        scale(a, 1.0 / l)
    }
}

pub fn mul4(a: &M4, b: &M4) -> M4 {
    std::array::from_fn(|k| {
        let (c, r) = (k / 4, k % 4);
        (d(a[r]) * d(b[c * 4])
            + d(a[4 + r]) * d(b[c * 4 + 1])
            + d(a[8 + r]) * d(b[c * 4 + 2])
            + d(a[12 + r]) * d(b[c * 4 + 3])) as f32
    })
}
pub fn mul3(a: &M3, b: &M3) -> M3 {
    std::array::from_fn(|k| {
        let (c, r) = (k / 3, k % 3);
        (d(a[r]) * d(b[c * 3]) + d(a[3 + r]) * d(b[c * 3 + 1]) + d(a[6 + r]) * d(b[c * 3 + 2])) as f32
    })
}
pub fn mul4v(m: &M4, v: [f32; 4]) -> [f32; 4] {
    std::array::from_fn(|r| {
        (d(m[r]) * d(v[0]) + d(m[4 + r]) * d(v[1]) + d(m[8 + r]) * d(v[2]) + d(m[12 + r]) * d(v[3])) as f32
    })
}
pub fn mul4p(m: &M4, v: V3) -> V3 {
    std::array::from_fn(|r| (d(m[r]) * d(v[0]) + d(m[4 + r]) * d(v[1]) + d(m[8 + r]) * d(v[2]) + d(m[12 + r])) as f32)
}
pub fn mul4d(m: &M4, v: V3) -> V3 {
    std::array::from_fn(|r| (d(m[r]) * d(v[0]) + d(m[4 + r]) * d(v[1]) + d(m[8 + r]) * d(v[2])) as f32)
}
pub fn mul3v(m: &M3, v: V3) -> V3 {
    std::array::from_fn(|r| (d(m[r]) * d(v[0]) + d(m[3 + r]) * d(v[1]) + d(m[6 + r]) * d(v[2])) as f32)
}
pub fn m3_of(m: &M4) -> M3 {
    [m[0], m[1], m[2], m[4], m[5], m[6], m[8], m[9], m[10]]
}
pub fn m4_of(m: &M3) -> M4 {
    [m[0], m[1], m[2], 0., m[3], m[4], m[5], 0., m[6], m[7], m[8], 0., 0., 0., 0., 1.]
}
pub fn translation(t: V3) -> M4 {
    let mut m = ID4;
    m[12..15].copy_from_slice(&t);
    m
}
pub fn scaling(s: V3) -> M4 {
    let mut m = ID4;
    m[0] = s[0];
    m[5] = s[1];
    m[10] = s[2];
    m
}
pub fn transpose4(m: &M4) -> M4 {
    std::array::from_fn(|k| m[(k % 4) * 4 + k / 4])
}

/// `m * rotation(angle about axis)`.
pub fn rotate4(m: &M4, angle: f64, axis: V3) -> M4 {
    let (mut x, mut y, mut z) = (d(axis[0]), d(axis[1]), d(axis[2]));
    let l = (x * x + y * y + z * z).sqrt();
    if l != 1.0 {
        let l = 1.0 / l;
        x *= l;
        y *= l;
        z *= l
    }
    let (s, c) = (angle.sin(), angle.cos());
    let t = 1.0 - c;
    let b = [
        [x * x * t + c, y * x * t + z * s, z * x * t - y * s],
        [x * y * t - z * s, y * y * t + c, z * y * t + x * s],
        [x * z * t + y * s, y * z * t - x * s, z * z * t + c],
    ];
    let mut o = *m;
    for k in 0..3 {
        for r in 0..4 {
            o[k * 4 + r] = (d(m[r]) * b[k][0] + d(m[4 + r]) * b[k][1] + d(m[8 + r]) * b[k][2]) as f32
        }
    }
    o
}
/// Rx * Ry * Rz, rounded once at the end.
pub fn euler(x: f64, y: f64, z: f64) -> M4 {
    let ((sx, cx), (sy, cy), (sz, cz)) = (x.sin_cos(), y.sin_cos(), z.sin_cos());
    [
        cy * cz,
        sx * sy * cz + cx * sz,
        sx * sz - cx * sy * cz,
        0.,
        -cy * sz,
        cx * cz - sx * sy * sz,
        cx * sy * sz + sx * cz,
        0.,
        sy,
        -sx * cy,
        cx * cy,
        0.,
        0.,
        0.,
        0.,
        1.,
    ]
    .map(|v| v as f32)
}
/// `m * R`, with the transposed sign convention of TSM's `Mat3.rotate` resolved to the usual right-handed one.
pub fn rotate3(m: &M3, angle: f64, axis: V3) -> M3 {
    m3_of(&rotate4(&m4_of(m), angle, axis))
}

pub fn inverse4(m: &M4) -> M4 {
    let a = |c: usize, r: usize| d(m[c * 4 + r]);
    let (a00, a10, a20, a30, a01, a11, a21, a31) =
        (a(0, 0), a(0, 1), a(0, 2), a(0, 3), a(1, 0), a(1, 1), a(1, 2), a(1, 3));
    let (a02, a12, a22, a32, a03, a13, a23, a33) =
        (a(2, 0), a(2, 1), a(2, 2), a(2, 3), a(3, 0), a(3, 1), a(3, 2), a(3, 3));
    let (d00, d01, d02) = (a00 * a11 - a01 * a10, a00 * a12 - a02 * a10, a00 * a13 - a03 * a10);
    let (d03, d04, d05) = (a01 * a12 - a02 * a11, a01 * a13 - a03 * a11, a02 * a13 - a03 * a12);
    let (d06, d07, d08) = (a20 * a31 - a21 * a30, a20 * a32 - a22 * a30, a20 * a33 - a23 * a30);
    let (d09, d10, d11) = (a21 * a32 - a22 * a31, a21 * a33 - a23 * a31, a22 * a33 - a23 * a32);
    let det = 1.0 / (d00 * d11 - d01 * d10 + d02 * d09 + d03 * d08 - d04 * d07 + d05 * d06);
    [
        (a11 * d11 - a12 * d10 + a13 * d09) * det,
        (-a10 * d11 + a12 * d08 - a13 * d07) * det,
        (a10 * d10 - a11 * d08 + a13 * d06) * det,
        (-a10 * d09 + a11 * d07 - a12 * d06) * det,
        (-a01 * d11 + a02 * d10 - a03 * d09) * det,
        (a00 * d11 - a02 * d08 + a03 * d07) * det,
        (-a00 * d10 + a01 * d08 - a03 * d06) * det,
        (a00 * d09 - a01 * d07 + a02 * d06) * det,
        (a31 * d05 - a32 * d04 + a33 * d03) * det,
        (-a30 * d05 + a32 * d02 - a33 * d01) * det,
        (a30 * d04 - a31 * d02 + a33 * d00) * det,
        (-a30 * d03 + a31 * d01 - a32 * d00) * det,
        (-a21 * d05 + a22 * d04 - a23 * d03) * det,
        (a20 * d05 - a22 * d02 + a23 * d01) * det,
        (-a20 * d04 + a21 * d02 - a23 * d00) * det,
        (a20 * d03 - a21 * d01 + a22 * d00) * det,
    ]
    .map(|x| x as f32)
}

pub fn perspective(fov_deg: f64, aspect: f64, near: f64, far: f64) -> M4 {
    let top = near * ((fov_deg * std::f64::consts::PI) / 360.0).tan();
    let right = top * aspect;
    let (rl, tb, fn_) = (right - -right, top - -top, far - near);
    let mut m = [0f32; 16];
    m[0] = ((near * 2.0) / rl) as f32;
    m[5] = ((near * 2.0) / tb) as f32;
    m[10] = (-(far + near) / fn_) as f32;
    m[11] = -1.0;
    m[14] = (-(far * near * 2.0) / fn_) as f32;
    m
}
/// Orthographic projection with GL's -1..1 depth.
pub fn ortho(l: f64, r: f64, b: f64, t: f64, n: f64, f: f64) -> M4 {
    let mut m = [0f32; 16];
    m[0] = (2.0 / (r - l)) as f32;
    m[5] = (2.0 / (t - b)) as f32;
    m[10] = (-2.0 / (f - n)) as f32;
    m[12] = (-(r + l) / (r - l)) as f32;
    m[13] = (-(t + b) / (t - b)) as f32;
    m[14] = (-(f + n) / (f - n)) as f32;
    m[15] = 1.0;
    m
}
pub fn look_at(eye: V3, target: V3, up: V3) -> M4 {
    if (0..3).all(|i| (d(eye[i]) - d(target[i])).abs() <= 1e-5) {
        return ID4;
    }
    let z = norm(sub(eye, target));
    let x = norm(cross(up, z));
    let y = norm(cross(z, x));
    [
        x[0],
        y[0],
        z[0],
        0.,
        x[1],
        y[1],
        z[1],
        0.,
        x[2],
        y[2],
        z[2],
        0.,
        -dot(x, eye) as f32,
        -dot(y, eye) as f32,
        -dot(z, eye) as f32,
        1.,
    ]
}

pub fn quat_axis(axis: V3, angle: f64) -> Q {
    let (s, c) = ((angle * 0.5).sin(), (angle * 0.5).cos());
    [(d(axis[0]) * s) as f32, (d(axis[1]) * s) as f32, (d(axis[2]) * s) as f32, c as f32]
}
pub fn qmul(a: Q, b: Q) -> Q {
    let (a, b) = (a.map(d), b.map(d));
    [
        (a[0] * b[3] + a[3] * b[0] + a[1] * b[2] - a[2] * b[1]) as f32,
        (a[1] * b[3] + a[3] * b[1] + a[2] * b[0] - a[0] * b[2]) as f32,
        (a[2] * b[3] + a[3] * b[2] + a[0] * b[1] - a[1] * b[0]) as f32,
        (a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2]) as f32,
    ]
}
pub fn qnorm(q: Q) -> Q {
    let l = q.iter().map(|x| d(*x) * d(*x)).sum::<f64>().sqrt();
    if l == 0.0 {
        [0.; 4]
    } else {
        let l = 1.0 / l;
        q.map(|x| (d(x) * l) as f32)
    }
}
pub fn quat_m3(q: Q) -> M3 {
    let [x, y, z, w] = q.map(d);
    let (x2, y2, z2) = (x + x, y + y, z + z);
    let (xx, xy, xz, yy, yz, zz, wx, wy, wz) = (x * x2, x * y2, x * z2, y * y2, y * z2, z * z2, w * x2, w * y2, w * z2);
    [1. - (yy + zz), xy + wz, xz - wy, xy - wz, 1. - (xx + zz), yz + wx, xz + wy, yz - wx, 1. - (xx + yy)]
        .map(|v| v as f32)
}
pub fn m3_quat(m: &M3) -> Q {
    let v = m.map(d);
    let (m00, m01, m02, m10, m11, m12, m20, m21, m22) = (v[0], v[3], v[6], v[1], v[4], v[7], v[2], v[5], v[8]);
    let c = [m00 + m11 + m22, m00 - m11 - m22, m11 - m00 - m22, m22 - m00 - m11];
    let mut k = 0;
    for i in 1..4 {
        if c[i] > c[k] {
            k = i
        }
    }
    let big = (c[k] + 1.0).sqrt() * 0.5;
    let t = 0.25 / big;
    match k {
        0 => [(m21 - m12) * t, (m02 - m20) * t, (m10 - m01) * t, big],
        1 => [big, (m01 + m10) * t, (m20 + m02) * t, (m21 - m12) * t],
        2 => [(m01 + m10) * t, big, (m12 + m21) * t, (m02 - m20) * t],
        _ => [(m20 + m02) * t, (m12 + m21) * t, big, (m10 - m01) * t],
    }
    .map(|v| v as f32)
}
pub fn slerp(a: Q, b: Q, t: f64) -> Q {
    let (a_, b_) = (a.map(d), b.map(d));
    let c: f64 = a_[0] * b_[0] + a_[1] * b_[1] + a_[2] * b_[2] + a_[3] * b_[3];
    if c.abs() >= 1.0 {
        return a;
    }
    let (h, s) = (c.acos(), (1.0 - c * c).sqrt());
    let (ra, rb) = if s.abs() < 0.001 { (0.5, 0.5) } else { (((1.0 - t) * h).sin() / s, (t * h).sin() / s) };
    std::array::from_fn(|i| (a_[i] * ra + b_[i] * rb) as f32)
}
