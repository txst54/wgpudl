//! Resolve the graph rooted at a draw. Each sampled function runs once per draw.
use super::*;
use crate::{
    geo::Mesh,
    gpu::TargetSpec,
    kernel::{
        render::{compile, Options, Render},
        T,
    },
};
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Cache {
    shaders: HashMap<String, Rc<Render>>,
    images: HashMap<(usize, usize), V>,
}

#[derive(Default)]
struct Graph {
    active: HashSet<usize>,
    done: HashMap<usize, (V, V)>,
}

fn error(s: impl Into<String>) -> Error {
    Error::new(0, s)
}

impl Vm {
    pub(super) fn render_functions(
        &mut self,
        what: &V,
        with: &[V],
        named: &[(Name, V)],
        to: Option<&V>,
        fp: usize,
    ) -> R<()> {
        let mut graph = Graph::default();
        self.render_stage(what, with, named, to, fp, &mut graph)
    }

    fn render_stage(
        &mut self,
        what: &V,
        with: &[V],
        named: &[(Name, V)],
        to: Option<&V>,
        fp: usize,
        graph: &mut Graph,
    ) -> R<()> {
        let defs = with
            .iter()
            .map(|v| match v {
                V::Fn(c) => Ok(c.def.clone()),
                _ => Err(error("use either script functions or shader files for a draw")),
            })
            .collect::<R<Vec<_>>>()?;
        let screen = matches!(what,V::Str(s) if &**s=="screen");
        let mut attrs = if screen {
            vec![("pos".into(), T::V(2)), ("uv".into(), T::V(2))]
        } else {
            let mesh = what.downcast::<Mesh>().ok_or_else(|| error("render functions need a mesh or screen"))?;
            let mut attrs = vec![];
            for (name, data) in mesh.attrs.borrow().iter() {
                let V::List(l) = data else { continue };
                let items = l.data.borrow();
                if items.len() == 0 {
                    return Ok(());
                }
                let name = canonical(name);
                if !name.bytes().all(|c| c.is_ascii_alphanumeric()) {
                    return self.err("invalid mesh attribute name");
                }
                let t = loops::ty(&items.get(0));
                if matches!(t, T::F | T::V(_)) {
                    attrs.push((name, t))
                }
            }
            attrs
        };
        let depth_only = to.and_then(|v| v.downcast::<TargetSpec>()).is_some_and(|t| t.depth && t.formats.is_empty());
        // A color parameter can name a top-level function of vertex attributes.
        // Explicit draw inputs and mesh data take precedence over a function.
        let mut computed = vec![];
        let color = defs.last().filter(|_| !depth_only);
        if let Some((slot, color)) = self.prog.fns.iter().find(|(_, f)| color.is_some_and(|c| Rc::ptr_eq(c, f))) {
            let namespace = |slot: usize| self.prog.globals[slot].rsplit_once('.').map(|(ns, _)| ns);
            let scope = namespace(*slot);
            for (name, _) in &color.params {
                let key = canonical(name);
                if attrs.iter().any(|(n, _)| *n == key) || named.iter().any(|(n, _)| canonical(n) == key) {
                    continue;
                }
                if let Some((_, f)) =
                    self.prog.fns.iter().find(|(slot, f)| f.name == *name && namespace(*slot) == scope)
                {
                    computed.push(f.clone());
                }
            }
        }
        let mut flat = std::collections::BTreeSet::new();
        for (name, data) in named {
            if &**name == "flat" {
                let mut add = |value: &V| match value {
                    V::Str(n) => {
                        flat.insert(canonical(n));
                        Ok(())
                    }
                    _ => Err(error("flat takes an attribute name or a list of names")),
                };
                match data {
                    V::List(l) => {
                        for v in l.data.borrow().iter() {
                            add(&v)?;
                        }
                    }
                    _ => add(data)?,
                }
                continue;
            }
            // Extra attributes in a draw may be per-instance arrays or constant values.
            let key = canonical(name);
            if !defs.iter().chain(&computed).any(|f| f.params.iter().any(|(n, _)| canonical(n) == key)) {
                continue;
            }
            let t = match data {
                V::List(l) => {
                    let a = l.data.borrow();
                    if a.len() == 0 {
                        return Ok(());
                    }
                    loops::ty(&a.get(0))
                }
                value => loops::ty(value),
            };
            if !matches!(t, T::F | T::V(_)) || !key.bytes().all(|c| c.is_ascii_alphanumeric()) {
                return self.err(format!("invalid draw attribute `{name}`"));
            }
            if let Some(a) = attrs.iter_mut().find(|a| a.0 == key) {
                a.1 = t;
            } else {
                attrs.push((key, t));
            }
        }
        let options = Options {
            camera: !screen && self.host.camera.is_some(),
            bottom_left: self.host.bottom_left,
            depth_only,
            flat,
        };
        let ids: Vec<_> = defs.iter().map(|d| Rc::as_ptr(d) as usize).collect();
        let id = *ids.last().ok_or_else(|| error("missing color function"))?;
        if !graph.active.insert(id) {
            return self.err(format!("cycle in sampled passes at `{}`", defs.last().unwrap().name));
        }
        let key = format!("{ids:?}:{attrs:?}:{options:?}");
        let mut cached = self.shaders.shaders.get(&key).cloned();
        let mut captures = vec![];
        if let Some(r) = &cached {
            let mut fits = true;
            for i in &r.inputs {
                let v = self.stage_capture(&i.place, fp, with)?;
                fits &= match (&v, i.ty) {
                    (V::List(l), T::L(crate::kernel::El::Vec(n, _))) => {
                        matches!(&*l.data.borrow(),Items::Vecs(m,_) if *m==n)
                    }
                    (V::List(l), T::L(crate::kernel::El::Num(_))) => matches!(&*l.data.borrow(), Items::Nums(_)),
                    _ => i.fits(loops::ty(&v)),
                };
                captures.push(v)
            }
            if !fits {
                cached = None
            }
        }
        let shader = match cached {
            Some(s) => s,
            None => {
                let s = Rc::new(compile(&defs, &attrs, &computed, &options, &mut |p| {
                    let v = self.stage_capture(p, fp, with)?;
                    let t = loops::ty(&v);
                    Ok((v, t))
                })?);
                if self.gpu.is_none() {
                    crate::shader::compile_wgsl(&s.wgsl).map_err(error)?;
                }
                captures = s.inputs.iter().map(|i| self.stage_capture(&i.place, fp, with)).collect::<R<_>>()?;
                self.shaders.shaders.insert(key, s.clone());
                s
            }
        };
        let mut textures = vec![];
        for (p, compare) in &shader.textures {
            let v = self.stage_capture(p, fp, with)?;
            let target = v.downcast::<TargetSpec>();
            if *compare && !target.is_some_and(|t| t.depth) {
                return self.err("sample(image, uv, z) needs a target with depth");
            }
            if !compare && target.is_some_and(|t| t.formats.is_empty()) {
                return self.err("sample a depth-only target with sample(image, uv, z)");
            }
            if let V::Fn(c) = &v {
                let child = Rc::as_ptr(c) as usize;
                if let Some((_, image)) = graph.done.get(&child) {
                    textures.push(image.clone());
                    continue;
                }
                let (w, h) = to.and_then(|v| v.downcast::<TargetSpec>()).map_or(self.host.size, |t| (t.w, t.h));
                let image = self.shaders.images.entry((Rc::as_ptr(&c.def) as usize, graph.done.len())).or_default();
                if !image.downcast::<TargetSpec>().is_some_and(|t| (t.w, t.h) == (w, h)) {
                    *image = V::native(TargetSpec {
                        id: fresh_id(),
                        w,
                        h,
                        formats: vec![wgpu::TextureFormat::Rgba16Float],
                        depth: false,
                        nearest: false,
                        clear: [0.; 4],
                        made: Default::default(),
                    });
                }
                let image = image.clone();
                self.render_stage(&V::str("screen"), std::slice::from_ref(&v), &[], Some(&image), fp, graph)?;
                // Keep the closure alive while its address identifies a node.
                graph.done.insert(child, (v, image.clone()));
                textures.push(image);
            } else if v.downcast::<TargetSpec>().is_some() || v.downcast::<crate::gpu::TexSpec>().is_some() {
                textures.push(v)
            } else {
                return self.err("sample needs a texture, color target or render function");
            }
        }
        graph.active.remove(&id);
        let Some(gpu) = &mut self.gpu else { return Ok(()) };
        let program = gpu.program(&[&shader.wgsl], false, &|_| None, &[]).map_err(error)?;
        let slots = gpu.programs[program]
            .slots
            .iter()
            .map(|s| match s.places[0] {
                Place::Attr { .. } => {
                    named.iter().find(|(n, _)| canonical(n) == canonical(&s.name)).map_or(V::Nil, |(_, v)| v.clone())
                }
                Place::Sampler { .. } => V::Nil,
                Place::Texture { .. } => textures[s.name[3..].parse::<usize>().unwrap()].clone(),
                _ if s.name == "viewProj" => V::Nil,
                _ => captures[s.name[1..].parse::<usize>().unwrap()].clone(),
            })
            .collect();
        gpu.draw(Draw { program, what, slots, opts: named, to }, &self.host).map_err(error)
    }
}
