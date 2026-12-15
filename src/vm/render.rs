//! Resolve the graph rooted at a draw. Each sampled function runs once per draw.
use super::*;
use crate::{
    geo::Mesh,
    gpu::TargetSpec,
    kernel::{
        render::{compile, Render},
        T,
    },
};
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Cache {
    shaders: HashMap<String, Rc<Render>>,
    images: HashMap<usize, V>,
}

#[derive(Default)]
struct Graph {
    active: HashSet<usize>,
    done: HashSet<usize>,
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
                V::Fn(c) if c.caught.is_empty() && c.this.is_none() => Ok(c.def.clone()),
                _ => Err(error("render stages must be script functions without local captures")),
            })
            .collect::<R<Vec<_>>>()?;
        let screen = matches!(what,V::Str(s) if &**s=="screen");
        let attrs = if screen {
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
        let camera = !screen && self.host.camera.is_some();
        let ids: Vec<_> = defs.iter().map(|d| Rc::as_ptr(d) as usize).collect();
        let id = *ids.last().ok_or_else(|| error("missing color function"))?;
        if !graph.active.insert(id) {
            return self.err(format!("cycle in sampled passes at `{}`", defs.last().unwrap().name));
        }
        let key = format!("{ids:?}:{attrs:?}:{camera}");
        let mut cached = self.shaders.shaders.get(&key).cloned();
        let mut captures = vec![];
        if let Some(r) = &cached {
            let mut fits = true;
            for i in &r.inputs {
                let v = self.capture(&i.place, fp)?;
                if !matches!(i.ty, T::L(_)) {
                    fits &= i.fits(loops::ty(&v))
                }
                captures.push(v)
            }
            if !fits {
                cached = None
            }
        }
        let shader = match cached {
            Some(s) => s,
            None => {
                let s = Rc::new(compile(&defs, &attrs, camera, &mut |p| {
                    let v = self.capture(p, fp)?;
                    let t = loops::ty(&v);
                    Ok((v, t))
                })?);
                if self.gpu.is_none() {
                    crate::shader::compile_wgsl(&s.wgsl).map_err(error)?;
                }
                captures = s.inputs.iter().map(|i| self.capture(&i.place, fp)).collect::<R<_>>()?;
                self.shaders.shaders.insert(key, s.clone());
                s
            }
        };
        let mut textures = vec![];
        for p in &shader.textures {
            let v = self.capture(p, fp)?;
            if let V::Fn(c) = &v {
                let child = Rc::as_ptr(&c.def) as usize;
                let (w, h) = to.and_then(|v| v.downcast::<TargetSpec>()).map_or(self.host.size, |t| (t.w, t.h));
                let image = self.shaders.images.entry(child).or_default();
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
                if !graph.done.contains(&child) {
                    self.render_stage(&V::str("screen"), &[v], &[], Some(&image), fp, graph)?;
                    graph.done.insert(child);
                }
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
                Place::Attr { .. } | Place::Sampler { .. } => V::Nil,
                Place::Texture { .. } => textures[s.name[3..].parse::<usize>().unwrap()].clone(),
                _ if s.name == "viewProj" => V::Nil,
                _ => captures[s.name[1..].parse::<usize>().unwrap()].clone(),
            })
            .collect();
        gpu.draw(Draw { program, what, slots, opts: named, to }, &self.host).map_err(error)
    }
}
