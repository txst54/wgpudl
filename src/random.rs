//! Seeded random numbers: sfc32 keyed by a string, as in the `rand-seed` package.
use crate::lang::R;
use crate::value::*;
use std::cell::Cell;

pub struct Rng(Cell<[u32; 4]>);

impl Rng {
    pub fn new(seed: &str) -> Rng {
        let mut h = 2166136261u32;
        for c in seed.encode_utf16() {
            h = (h ^ c as u32).wrapping_mul(16777619)
        }
        let mut next = || {
            h = h.wrapping_add(h << 13);
            h ^= h >> 7;
            h = h.wrapping_add(h << 3);
            h ^= h >> 17;
            h = h.wrapping_add(h << 5);
            h
        };
        let r = Rng(Cell::new([next(), next(), next(), next()]));
        r
    }
    pub fn next(&self) -> f64 {
        let [a, b, c, d] = self.0.get();
        let t = a.wrapping_add(b);
        let a = b ^ (b >> 9);
        let b = c.wrapping_add(c << 3);
        let c = (c << 21) | (c >> 11);
        let d = d.wrapping_add(1);
        let t = t.wrapping_add(d);
        self.0.set([a, b, c.wrapping_add(t), d]);
        t as f64 / 4294967296.0
    }
}
impl Native for Rng {
    fn kind(&self) -> &'static str {
        "random generator"
    }
    fn call(&self, n: &str, a: &CallArgs) -> Option<R<V>> {
        match n {
            "next" => Some(Ok(V::Num(self.next()))),
            "range" => Some((|| {
                let (l, h) = (a.num(0, "lo")?, a.num(1, "hi")?);
                Ok(V::Num(l + (h - l) * self.next()))
            })()),
            _ => None,
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
