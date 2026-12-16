//! A look-at camera with the usual moves. `back` points from the target to the eye.
use crate::lang::R;
use crate::math::*;
use crate::value::*;
use std::cell::Cell;

pub struct Camera {
    pub eye: Cell<V3>,
    pub back: Cell<V3>,
    pub up: Cell<V3>,
    pub right: Cell<V3>,
    pub dist: Cell<f64>,
    pub fov: Cell<f64>,
    pub aspect: Cell<Option<f64>>,
    pub near: Cell<f64>,
    pub far: Cell<f64>,
    /// Canvas aspect, used until `aspect` is set.
    pub canvas: Cell<f64>,
    /// Half-height of an orthographic view; 0 = perspective.
    pub ortho: Cell<f64>,
    /// Eye, target and up it was created with, for `reset`.
    start: [V3; 3],
}

// Use shader precision throughout projection and picking. Mixing f32 and f64
// here can move the cursor by a few ulps at every update of a drag.
fn dot32(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn unit32(v: V3) -> V3 {
    let l = dot32(v, v).sqrt();
    if l > 1e-8 {
        v.map(|x| x / l)
    } else {
        [0., 0., 1.]
    }
}
fn cross32(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

impl Camera {
    /// Set an absolute camera pose, including the reference up direction.
    pub fn aim(&self, eye: V3, target: V3, up: V3) {
        let delta = sub(eye, target);
        let back = unit32(delta);
        let right = unit32(cross32(up, back));
        self.eye.set(eye);
        self.back.set(back);
        self.right.set(right);
        self.up.set(cross32(back, right));
        self.dist.set(dot32(delta, delta).sqrt() as f64);
    }

    /// Unproject a screen point to the plane through a world point. A
    /// parallel ray leaves the point where it is.
    pub fn unproject(&self, x: f32, y: f32, through: V3, normal: V3) -> V3 {
        let (eye, back, up, right) = (self.eye.get(), self.back.get(), self.up.get(), self.right.get());
        let aspect = self.aspect.get().unwrap_or(self.canvas.get()) as f32;
        let (origin, dir) = if self.ortho.get() != 0. {
            let h = self.ortho.get() as f32;
            (std::array::from_fn(|i| eye[i] + x * aspect * h * right[i] + y * h * up[i]), back.map(|v| -v))
        } else {
            // Analytic inverse perspective, with WebGPU depth in [0, 1].
            let f = 1. / (self.fov.get() as f32 * std::f32::consts::PI / 360.).tan();
            let (near, far) = (self.near.get() as f32, self.far.get() as f32);
            let w = (near - far) / (near * far);
            let point = |z: f32| {
                let inv = 1. / (w * z + 1. / near);
                std::array::from_fn(|i| {
                    (right[i] * (aspect / f) * x
                        + up[i] * (1. / f) * y
                        + eye[i] * w * z
                        + (-back[i] + eye[i] * (1. / near)))
                        * inv
                })
            };
            (eye, unit32(sub(point(1.), point(0.))))
        };
        let normal = unit32(normal);
        let denom = dot32(normal, dir);
        if denom.abs() < 1e-6 {
            return through;
        }
        let dist = dot32(normal, sub(through, origin)) / denom;
        std::array::from_fn(|i| origin[i] + dist * dir[i])
    }

    pub fn new(eye: V3, target: V3, up: V3, fov: f64, near: f64, far: f64) -> Camera {
        let back = norm(sub(eye, target));
        let right = norm(cross(up, back));
        Camera {
            eye: Cell::new(eye),
            back: Cell::new(back),
            right: Cell::new(right),
            up: Cell::new(norm(cross(back, right))),
            dist: Cell::new(len(sub(eye, target))),
            fov: Cell::new(fov),
            aspect: Cell::new(None),
            near: Cell::new(near),
            far: Cell::new(far),
            canvas: Cell::new(1.0),
            ortho: Cell::new(0.0),
            start: [eye, target, up],
        }
    }
    pub fn target(&self) -> V3 {
        add(self.eye.get(), scale(self.back.get(), -self.dist.get()))
    }
    /// Aim at a point, keeping the eye where it is and the horizon where it was.
    pub fn look(&self, target: V3) {
        let d = sub(self.eye.get(), target);
        let back = norm(d);
        let right = norm(cross(self.up.get(), back));
        self.back.set(back);
        self.right.set(right);
        self.up.set(norm(cross(back, right)));
        self.dist.set(len(d));
    }
    /// Move the eye along `dir`; `pan` drags the target along too.
    pub fn shift(&self, dir: V3, by: f64, pan: bool) {
        let (d, t) = (scale(norm(dir), by), self.target());
        self.eye.set(add(self.eye.get(), d));
        self.look(if pan { add(t, d) } else { t });
    }
    pub fn rotate(&self, axis: V3, angle: f64, about: Option<V3>) {
        let l = len(axis);
        if l == 0.0 || l.is_nan() {
            return;
        }
        let m = rotate4(&ID4, angle, norm(axis));
        self.up.set(mul4p(&m, self.up.get()));
        self.back.set(mul4p(&m, self.back.get()));
        self.right.set(mul4p(&m, self.right.get()));
        if let Some(p) = about {
            self.eye.set(add(p, mul4p(&m, sub(self.eye.get(), p))))
        }
    }
    pub fn view(&self) -> M4 {
        look_at(self.eye.get(), self.target(), self.up.get())
    }
    pub fn proj(&self) -> M4 {
        let a = self.aspect.get().unwrap_or(self.canvas.get());
        match self.ortho.get() {
            0.0 => perspective(self.fov.get(), a, self.near.get(), self.far.get()),
            h => ortho(-h * a, h * a, -h, h, self.near.get(), self.far.get()),
        }
    }
    /// World-space direction through a point given in -1..1 screen coordinates (not normalised).
    pub fn ray(&self, x: f64, y: f64) -> V3 {
        let inv = inverse4(&mul4(&self.proj(), &self.view()));
        let p = mul4v(&inv, [x as f32, y as f32, -1.0, 1.0]);
        sub(std::array::from_fn(|i| (p[i] as f64 * (1.0 / p[3] as f64)) as f32), self.eye.get())
    }
}

impl Native for Camera {
    fn kind(&self) -> &'static str {
        "camera"
    }
    fn get(&self, n: &str) -> Option<V> {
        Some(match n {
            "eye" | "pos" => V::v3_of(self.eye.get()),
            "target" => V::v3_of(self.target()),
            "back" => V::v3_of(self.back.get()),
            "forward" => V::v3_of(scale(self.back.get(), -1.0)),
            "up" => V::v3_of(self.up.get()),
            "right" => V::v3_of(self.right.get()),
            "dist" => V::Num(self.dist.get()),
            "fov" => V::Num(self.fov.get()),
            "near" => V::Num(self.near.get()),
            "far" => V::Num(self.far.get()),
            "aspect" => V::Num(self.aspect.get().unwrap_or(self.canvas.get())),
            "view" => V::m4(self.view()),
            "proj" => V::m4(self.proj()),
            "viewproj" => V::m4(mul4(&self.proj(), &self.view())),
            _ => return None,
        })
    }
    fn set(&self, n: &str, v: V) -> bool {
        match (n, &v) {
            ("eye" | "pos", v) if v.v3().is_some() => self.eye.set(v.v3().unwrap()),
            ("target", v) if v.v3().is_some() => self.look(v.v3().unwrap()),
            ("fov", V::Num(x)) => self.fov.set(*x),
            ("near", V::Num(x)) => self.near.set(*x),
            ("far", V::Num(x)) => self.far.set(*x),
            ("aspect", V::Num(x)) => self.aspect.set(Some(*x)),
            _ => return false,
        }
        true
    }
    fn call(&self, n: &str, a: &CallArgs) -> Option<R<V>> {
        Some((|| {
            match n {
                "aim" => self.aim(a.v3(0, "eye")?, a.v3(1, "target")?, a.v3_or(2, "up", [0., 1., 0.])?),
                "unproject" => {
                    let V::Vec(2, xy) = a.want(0, "ndc")? else {
                        return a.err("unproject expects a vec2 in normalized screen coordinates");
                    };
                    return Ok(V::v3_of(self.unproject(
                        xy[0],
                        xy[1],
                        a.v3(1, "through")?,
                        a.v3_or(2, "normal", self.back.get())?,
                    )));
                }
                "dolly" => self.shift(self.back.get(), a.num(0, "by")?, false),
                "pan" => self.shift(a.v3(0, "dir")?, a.num(1, "by")?, true),
                "rotate" => self.rotate(a.v3(0, "axis")?, a.num(1, "angle")?, a.get(2, "about").and_then(V::v3)),
                "orbit" => self.rotate(a.v3(0, "axis")?, a.num(1, "angle")?, Some(self.target())),
                "reset" => {
                    let [e, t, u] = self.start;
                    let c = Camera::new(e, t, u, 0.0, 0.0, 0.0);
                    self.eye.set(e);
                    self.back.set(c.back.get());
                    self.up.set(c.up.get());
                    self.right.set(c.right.get());
                    self.dist.set(c.dist.get())
                }
                // carry the camera so that it looks at a new point from the same offset
                "follow" => self.eye.set(add(a.v3(0, "target")?, scale(self.back.get(), self.dist.get()))),
                "ray" => {
                    return Ok(V::v3_of(match a.get(0, "at") {
                        Some(V::Vec(_, c)) => self.ray(c[0] as f64, c[1] as f64),
                        _ => self.ray(a.num(0, "x")?, a.num(1, "y")?),
                    }))
                }
                "copy" => {
                    return Ok(V::native(Camera {
                        eye: self.eye.clone(),
                        back: self.back.clone(),
                        up: self.up.clone(),
                        right: self.right.clone(),
                        dist: self.dist.clone(),
                        fov: self.fov.clone(),
                        aspect: self.aspect.clone(),
                        near: self.near.clone(),
                        far: self.far.clone(),
                        canvas: self.canvas.clone(),
                        ortho: self.ortho.clone(),
                        start: self.start,
                    }))
                }
                _ => return a.err(format!("a camera has no method `{n}`")),
            }
            Ok(V::Nil)
        })())
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unproject_to_plane() {
        let c = Camera::new([0., 0., 2.], [0.; 3], [0., 1., 0.], 90., 0.1, 100.);
        c.aim([2., 0., 0.], [0.; 3], [0., 1., 0.]);
        let hit = c.unproject(0.5, -0.5, [0.; 3], c.back.get());
        assert!(len(sub(hit, [0., -1., -1.])) < 1e-4);
        c.ortho.set(4.);
        assert_eq!(c.unproject(0.5, -0.5, [0.; 3], c.back.get()), [0., -2., -2.]);
    }
}
