//! Specialize once per loop and reuse the normal reflected compute path.
use super::*;
use crate::{
    gpu::Buf,
    kernel::{self, El, Kernel, Place, T},
};

#[derive(Default)]
pub(super) struct Plan {
    compiled: Option<(Option<T>, Kernel)>,
    types: HashMap<u64, (u64, T)>,
    flat: HashMap<usize, (u64, u64, V)>,
    order: HashMap<u64, (u64, V, Vec<usize>)>,
    scratch: HashMap<String, V>,
}

pub(super) fn ty(v: &V) -> T {
    match v {
        V::Num(_) => T::F,
        V::Bool(_) => T::B,
        V::Vec(n, _) => T::V(*n),
        V::Mat(m) => T::M(if matches!(**m, Mat::M3(_)) { 3 } else { 4 }),
        V::List(l) => T::L(match &*l.data.borrow() {
            Items::Nums(a) => El::Num(a.iter().all(|x| x.fract() == 0.)),
            Items::Vecs(w, a) => {
                let mut mask = (1 << w) - 1;
                for (i, x) in a.iter().enumerate() {
                    if x.fract() != 0. {
                        mask &= !(1 << (i % *w as usize));
                    }
                }
                El::Vec(*w, mask)
            }
            Items::Any(a) => match a.first().map(ty) {
                Some(T::M(n)) => El::Mat(n),
                Some(T::L(_)) => El::Lists(a.iter().all(|x| matches!(ty(x), T::L(El::Num(true))))),
                _ => return T::Other,
            },
        }),
        _ => T::Other,
    }
}

/// An odd prime keeps regular point grids from aliasing against a composite table size.
fn bucket_count(points: usize) -> usize {
    let mut n = (points * 2 + 1).max(31);
    while (3..).step_by(2).take_while(|d| *d <= n / *d).any(|d| n % d == 0) {
        n += 2;
    }
    n
}

impl Plan {
    fn kind(&mut self, v: &V) -> T {
        let V::List(l) = v else { return ty(v) };
        let ver = l.version.get();
        if let Some((n, t)) = self.types.get(&l.id) {
            if *n == ver {
                return *t;
            }
        }
        if self.types.len() > 128 {
            self.types.clear()
        }
        let t = ty(v);
        self.types.insert(l.id, (ver, t));
        t
    }
    fn buffer(&mut self, name: &str, count: usize) -> V {
        let v = self.scratch.entry(name.into()).or_default();
        if !v.downcast::<Buf>().is_some_and(|b| b.count == count) {
            *v = V::native(Buf { id: fresh_id(), count });
        }
        v.clone()
    }
    fn flatten(&mut self, k: usize, l: &List) -> R<V> {
        let ver = l.version.get();
        if let Some((id, n, v)) = self.flat.get(&k) {
            if *id == l.id && *n == ver {
                return Ok(v.clone());
            }
        }
        let rows = l.data.borrow();
        let mut data = vec![0.; rows.len() + 1];
        for (i, row) in rows.iter().enumerate() {
            data[i] = data.len() as f64;
            let V::List(row) = row else { return Err(Error::new(0, "expected lists of numbers")) };
            for x in row.data.borrow().iter() {
                data.push(x.num().ok_or_else(|| Error::new(0, "expected a number"))?)
            }
        }
        data[rows.len()] = data.len() as f64;
        let v = V::nums(data);
        self.flat.insert(k, (l.id, ver, v.clone()));
        Ok(v)
    }
}

impl Vm {
    pub(super) fn capture(&mut self, p: &Place, fp: usize) -> R<V> {
        self.stage_capture(p, fp, &[])
    }
    pub(super) fn stage_capture(&mut self, p: &Place, fp: usize, stages: &[V]) -> R<V> {
        match p {
            Place::Captured(i, k) | Place::Receiver(i, k) => {
                let Some(V::Fn(c)) = stages.get(*i) else { return self.err("missing shader function") };
                let v = if matches!(p, Place::Captured(..)) {
                    c.caught.get(*k).cloned()
                } else {
                    c.this.as_ref().and_then(|o| o.fields.borrow().get(*k).cloned())
                };
                v.ok_or_else(|| Error::new(0, "missing captured variable"))
            }
            Place::Global(k) => self.eval(&E::Global(*k), fp),
            Place::Derived(k) => self.derive(*k),
            Place::Local(k) => self.eval(&E::Local(*k), fp),
            Place::Field(k) => self.eval(&E::Field(*k), fp),
            Place::Previous => self.err("previous requires a sampled pass"),
            Place::Var(n) => Ok(self.var(n)),
            Place::Column(p, n) => {
                let V::List(rows) = self.stage_capture(p, fp, stages)? else {
                    return self.err("expected a list of records");
                };
                let mut values = vec![];
                for row in rows.data.borrow().iter() {
                    let V::Map(m) = row else { return self.err("expected a list of records") };
                    let v = m.get_str(n).ok_or_else(|| Error::new(0, format!("missing record field `{n}`")))?;
                    values.push(match v {
                        V::Bool(b) => V::Num(b as u8 as f64),
                        _ => v,
                    });
                }
                Ok(V::list(values))
            }
            Place::Member(p, n) => {
                let o = self.stage_capture(p, fp, stages)?;
                self.member(&o, n, crate::lang::parse::swizzle(n))
            }
        }
    }
    pub(super) fn gpu_loop(&mut self, l: &Rc<GpuLoop>, fp: usize) -> R<()> {
        let id = Rc::as_ptr(l) as usize;
        let mut plan = self.loops.remove(&id).unwrap_or_default();
        let (first, count, over) = match &l.over {
            E::Range(a, b, inc) => {
                let a = self.eval(a, fp)?.num().ok_or_else(|| Error::new(l.line, "expected a numeric range"))?;
                let b = self.eval(b, fp)?.num().ok_or_else(|| Error::new(l.line, "expected a numeric range"))?;
                (a, (b - a + *inc as u8 as f64).ceil() as usize, V::Nil)
            }
            e => match self.eval(e, fp)? {
                V::List(v) => {
                    let n = v.data.borrow().len();
                    (0., n, V::List(v))
                }
                V::Num(n) => (0., n.ceil() as usize, V::Nil),
                _ => return self.err("gpu for needs a count, range or list"),
            },
        };
        if count == 0 {
            self.loops.insert(id, plan);
            return Ok(());
        }
        let t = (!matches!(over, V::Nil)).then(|| plan.kind(&over));
        let mut compiled = plan.compiled.take();
        let mut values = vec![];
        if let Some((prev, k)) = &compiled {
            let mut fits = *prev == t;
            for input in &k.inputs {
                let v = self.capture(&input.place, fp)?;
                fits &= input.fits(plan.kind(&v));
                values.push(v)
            }
            if !fits {
                compiled = None
            }
        }
        let kernel = match compiled {
            Some((_, k)) => k,
            None => {
                let k = kernel::compile(l, t, &mut |p| {
                    let v = self.capture(p, fp)?;
                    let t = plan.kind(&v);
                    Ok((v, t))
                })?;
                values = k.inputs.iter().map(|x| self.capture(&x.place, fp)).collect::<R<_>>()?;
                plan.order.clear();
                k
            }
        };
        let radii = kernel
            .nears
            .iter()
            .map(|n| {
                self.eval(&n.radius, fp)?
                    .num()
                    .filter(|x| *x > 0.)
                    .ok_or_else(|| Error::new(l.line, "near needs a positive radius"))
            })
            .collect::<R<Vec<_>>>()?;
        if let Some(gpu) = &mut self.gpu {
            plan.run(gpu, &self.host, &kernel, values, over, first, count, &radii)?;
        } else {
            crate::shader::compile_wgsl(&kernel.wgsl).map_err(|e| Error::new(l.line, e))?;
        }
        plan.compiled = Some((t, kernel));
        self.loops.insert(id, plan);
        Ok(())
    }
}

type ArgsMap = HashMap<String, V>;
fn dispatch(g: &mut Gpu, h: &Host, src: &str, args: &ArgsMap, n: usize) -> R<()> {
    let err = |s: String| Error::new(0, s);
    let p = g.program(&[src], true, &|_| None, &[]).map_err(err)?;
    let slots = g.programs[p]
        .slots
        .iter()
        .map(|s| args.get(&s.name).cloned().ok_or_else(|| err(format!("missing kernel binding {}", s.name))))
        .collect::<R<_>>()?;
    g.dispatch(p, slots, &[n as f64], h).map_err(err)
}

impl Plan {
    fn run(
        &mut self,
        g: &mut Gpu,
        h: &Host,
        k: &Kernel,
        values: Vec<V>,
        over: V,
        first: f64,
        count: usize,
        radii: &[f64],
    ) -> R<()> {
        let mut args = ArgsMap::new();
        let mut sums = vec![];
        let mut lists = HashMap::new();
        for (i, (input, v)) in k.inputs.iter().zip(&values).enumerate() {
            let V::List(l) = v else {
                args.insert(format!("u{i}"), v.clone());
                continue;
            };
            if let Some(w) = lists.insert(l.id, input.written()) {
                if w || input.written() {
                    return Err(Error::new(0, "use a single name for each writable GPU list"));
                }
            }
            let n = l.data.borrow().len();
            let data = if matches!(input.ty, T::L(El::Lists(_))) { self.flatten(i, l)? } else { v.clone() };
            args.insert(format!("L{i}"), data);
            if let Some(w) = input.summed() {
                let name = format!("sum{i}");
                let sum = self.buffer(&name, n * w as usize);
                args.insert(name, sum.clone());
                sums.push((
                    kernel::apply_sums(input.ty, w),
                    n,
                    ArgsMap::from([
                        ("sum".into(), sum),
                        ("list".into(), v.clone()),
                        ("count".into(), V::Num(n as f64)),
                    ]),
                ));
            }
            if input.snapshot() {
                let name = format!("old{i}");
                let old = self.buffer(&name, n);
                g.snapshot(v, &old, input.ty).map_err(|e| Error::new(0, e))?;
                args.insert(name, old);
            }
        }
        for (i, near) in k.nears.iter().enumerate() {
            let points = &values[near.list];
            let V::List(l) = points else { unreachable!() };
            let n = l.data.borrow().len();
            let head = self.buffer(&format!("head{i}"), bucket_count(n));
            let next = self.buffer(&format!("next{i}"), n);
            g.clear_ints(&head).map_err(|e| Error::new(0, e))?;
            let grid = ArgsMap::from([
                ("points".into(), points.clone()),
                ("head".into(), head.clone()),
                ("next".into(), next.clone()),
                ("r".into(), V::Num(radii[i])),
                ("count".into(), V::Num(n as f64)),
            ]);
            dispatch(g, h, &kernel::build_grid(near.dim), &grid, n)?;
            args.insert(format!("head{i}"), head);
            args.insert(format!("next{i}"), next);
        }
        let mut sizes = vec![count];
        if let V::List(l) = &over {
            if !k.columns.is_empty() {
                let version = l.version.get();
                if !self.order.get(&l.id).is_some_and(|(v, ..)| *v == version) {
                    let (order, lens) = kernel::groups(&l.data.borrow(), &k.columns);
                    if self.order.len() >= 8 {
                        self.order.clear()
                    }
                    self.order.insert(l.id, (version, V::nums(order), lens));
                }
                let (_, order, lens) = &self.order[&l.id];
                args.insert("order".into(), order.clone());
                sizes = lens.clone();
            }
            args.insert("over".into(), over);
        }
        let mut offset = first;
        for n in sizes {
            args.insert("first".into(), V::Num(offset));
            args.insert("count".into(), V::Num(n as f64));
            dispatch(g, h, &k.wgsl, &args, n)?;
            offset += n as f64;
        }
        for (src, n, bindings) in sums {
            dispatch(g, h, &src, &bindings, n)?
        }
        Ok(())
    }
}
