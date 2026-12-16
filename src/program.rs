//! A linked shader program: its stages, its uniform blocks, and one `Slot` per thing the script must supply.
use crate::shader::*;
use std::collections::HashMap;

/// Where a value lands. One slot can feed several places (GLSL vertex and fragment uniforms with the same name).
#[derive(Clone, Debug)]
pub enum Place {
    Field {
        block: usize,
        offset: u32,
        ty: Ty,
    },
    Storage {
        group: u32,
        slot: u32,
        ty: Ty,
        writable: bool,
    },
    Texture {
        group: u32,
        slot: u32,
        dim: wgpu::TextureViewDimension,
        kind: TexKind,
        multisampled: bool,
    },
    Image {
        group: u32,
        slot: u32,
        format: wgpu::TextureFormat,
        dim: wgpu::TextureViewDimension,
        access: wgpu::StorageTextureAccess,
    },
    /// `of` is the slot whose texture decides the filtering (GLSL's combined samplers).
    Sampler {
        group: u32,
        slot: u32,
        comparison: bool,
        of: Option<usize>,
    },
    Attr {
        location: u32,
        kind: Kind,
        n: u8,
    },
}
#[derive(Clone, Debug)]
pub struct Slot {
    pub name: String,
    /** The uniform variable this is a field of. */
    pub parent: Option<String>,
    pub places: Vec<Place>,
}
#[derive(Clone, Debug)]
pub struct Block {
    pub group: u32,
    pub slot: u32,
    pub size: u32,
}

#[derive(Clone, Debug)]
pub struct Program {
    pub name: String,
    pub vertex: Option<Module>,
    pub fragment: Option<Module>,
    pub compute: Option<Module>,
    pub slots: Vec<Slot>,
    pub blocks: Vec<Block>,
    pub stages: HashMap<(u32, u32), wgpu::ShaderStages>,
    pub gl: bool,
}

impl Program {
    pub fn link(name: &str, mods: Vec<(Stage, Module)>) -> Result<Program, String> {
        let mut p = Program {
            name: name.into(),
            vertex: None,
            fragment: None,
            compute: None,
            slots: vec![],
            blocks: vec![],
            stages: HashMap::new(),
            gl: false,
        };
        for (s, m) in mods {
            p.gl |= m.gl;
            if s == Stage::Vertex {
                for a in &m.inputs {
                    p.add(&a.name, None, Place::Attr { location: a.location, kind: a.kind, n: a.n })
                }
            }
            for b in &m.bindings {
                if let Some(v) = p.stages.get_mut(&(b.group, b.slot)) {
                    *v |= b.stages;
                    continue;
                }
                p.stages.insert((b.group, b.slot), b.stages);
                let (group, slot) = (b.group, b.slot);
                match &b.res {
                    Res::Uniform { ty, size } => {
                        let block = p.blocks.len();
                        p.blocks.push(Block { group, slot, size: size.next_multiple_of(16) });
                        let packed = b.name.starts_with("WdlUniforms") || b.name.is_empty() || m.gl;
                        match ty {
                            Ty::Struct { fields, .. } => {
                                for (n, o, t) in fields {
                                    if !n.starts_with('_') {
                                        p.add(
                                            n,
                                            (!packed).then_some(&b.name),
                                            Place::Field { block, offset: *o, ty: t.clone() },
                                        )
                                    }
                                }
                            }
                            t => p.add(&b.name, None, Place::Field { block, offset: 0, ty: t.clone() }),
                        }
                    }
                    Res::Storage { ty, writable } => {
                        p.add(&b.name, None, Place::Storage { group, slot, ty: ty.clone(), writable: *writable })
                    }
                    Res::Texture { dim, kind, multisampled } => p.add(
                        &b.name,
                        None,
                        Place::Texture { group, slot, dim: *dim, kind: *kind, multisampled: *multisampled },
                    ),
                    Res::StorageTexture { dim, format, access } => {
                        p.add(&b.name, None, Place::Image { group, slot, format: *format, dim: *dim, access: *access })
                    }
                    Res::Sampler { comparison } => {
                        let of = b.name.strip_suffix("_smp").and_then(|t| p.slots.iter().position(|s| s.name == t));
                        let name = if of.is_some() || b.name == "wdl_smp" { String::new() } else { b.name.clone() };
                        p.slots.push(Slot {
                            name,
                            parent: None,
                            places: vec![Place::Sampler { group, slot, comparison: *comparison, of }],
                        });
                    }
                }
            }
            match s {
                Stage::Vertex => p.vertex = Some(m),
                Stage::Fragment => p.fragment = Some(m),
                Stage::Compute => p.compute = Some(m),
            }
        }
        // Composite script values (for example #bvh) flatten to separate GLSL bindings.
        // Pair samplers first, while slots still have their full shader names.
        for slot in &mut p.slots {
            if let Some((owner, member)) = slot.name.strip_prefix("wdl_field_").and_then(|n| n.rsplit_once('_')) {
                slot.parent = Some(owner.to_string());
                slot.name = member.to_string();
            }
        }
        Ok(p)
    }
    fn add(&mut self, name: &str, parent: Option<&String>, place: Place) {
        let attr = matches!(place, Place::Attr { .. });
        match self.slots.iter_mut().find(|s| {
            s.name == name && s.parent.as_ref() == parent && matches!(s.places[0], Place::Attr { .. }) == attr
        }) {
            Some(s) => s.places.push(place),
            None => self.slots.push(Slot { name: name.into(), parent: parent.cloned(), places: vec![place] }),
        }
    }
    /// Names of the textures this program samples.
    pub fn samples(&self) -> impl Iterator<Item = &str> {
        self.slots.iter().filter(|s| matches!(s.places[0], Place::Texture { .. })).map(|s| s.name.as_str())
    }
}

/// Read shader files by name and link them. `file` returns a file's text if it exists.
///
/// `"sponge"` means `shaders/sponge.glsl` (with `#vertex` / `#fragment` parts), `sponge.vert` + `sponge.frag`, or `sponge.wgsl`.
/// Two names take the vertex stage from the first and the fragment stage from the second. `"file:entry"` picks a WGSL entry point.
pub fn load(
    names: &[&str],
    compute: bool,
    file: &dyn Fn(&str) -> Option<String>,
    spare_vertex: &[String],
) -> Result<Program, String> {
    let mut varyings = HashMap::new();
    let title = names.join(" + ");
    let include = |n: &str| file(&format!("shaders/{n}")).or_else(|| file(n));
    let glsl = |path: &str, s: &str| {
        let explicit = [".wgsl", ".glsl", ".vert", ".frag"].iter().any(|ext| path.ends_with(ext));
        let parent = if path.contains('\n') || !explicit { "shaders/_" } else { path };
        expand_at(parent, s, file, &mut Default::default())
    };
    let (mut vs, mut fs, mut out): (Option<(String, String)>, Option<(String, String)>, Vec<(Stage, Module)>) =
        (None, None, vec![]);
    for full in names {
        let inline = full.contains('\n');
        let (n, entry) = match full.rsplit_once(':') {
            Some((a, b)) if !inline => (a, Some(b)),
            _ => (*full, None),
        };
        let explicit = [".wgsl", ".glsl", ".vert", ".frag"].into_iter().find(|ext| n.ends_with(ext));
        let try_file = |ext: &str| match explicit {
            Some(e) if e == ext => file(n).or_else(|| include(n)),
            Some(_) => None,
            None => include(&format!("{n}{ext}")),
        };
        let wgsl = if inline && full.contains("fn ") { Some(full.to_string()) } else { try_file(".wgsl") };
        if let Some(src) = wgsl {
            let modules = compile_wgsl(&glsl(n, &src)?).map_err(|e| format!("in shader \"{n}\":\n{e}"))?;
            if !modules.iter().any(|(s, m)| (*s == Stage::Compute) == compute && entry.is_none_or(|e| e == m.entry)) {
                let kind = if compute { "compute" } else { "render" };
                return Err(format!("no matching {kind} entry point in \"{full}\""));
            }
            for (s, m) in modules {
                if (s == Stage::Compute) == compute
                    && entry.is_none_or(|e| e == m.entry)
                    && !out.iter().any(|o| o.0 == s)
                {
                    out.push((s, m))
                }
            }
            continue;
        }
        if let Some(src) = if inline { Some(full.to_string()) } else { try_file(".glsl") } {
            let (v, mut f) = split_stages(&src);
            if let Some(entry) = entry {
                select_fragment(&mut f, entry)?;
            }
            if vs.is_none() {
                vs = v.map(|v| (n.to_string(), v))
            }
            if let Some(f) = f {
                fs = Some((n.to_string(), f))
            }
            continue;
        }
        let (v, f) = (try_file(".vert"), try_file(".frag"));
        if v.is_none() && f.is_none() {
            return Err(format!("no shader called \"{n}\": looked for shaders/{n}.glsl, .wgsl, .vert and .frag"));
        }
        if vs.is_none() {
            vs = v.map(|v| (n.to_string(), v))
        }
        if let Some(f) = f {
            fs = Some((n.to_string(), f))
        }
    }
    if !out.is_empty() {
        if !compute && !out.iter().any(|(s, _)| *s == Stage::Vertex) {
            return Err(format!("\"{title}\" has no vertex entry point"));
        }
        return Program::link(&title, out);
    }
    if compute {
        return Err(format!("\"{title}\" has no @compute entry point"));
    }
    // a lone fragment shader borrows a vertex shader that provides what it reads, or the built-in fullscreen one
    if vs.is_none() {
        let (path, f) = fs.as_ref().ok_or_else(|| format!("no shader stages in \"{title}\""))?;
        let need = stage_inputs(&glsl(path, f)?);
        vs = spare_vertex.iter().find_map(|n| {
            let v = include(&format!("{n}.vert"))
                .or_else(|| include(&format!("{n}.glsl")).and_then(|s| split_stages(&s).0))?;
            let have = stage_outputs(&glsl(n, &v).ok()?);
            need.iter().all(|n| have.contains(n)).then(|| (n.to_string(), v))
        });
        if vs.is_none() && need.len() <= 1 {
            let u = need.first().cloned().unwrap_or("uv".into());
            vs = Some(("fullscreen".into(), format!("attribute vec2 pos;\nvarying vec2 {u};\nvoid main() {{ {u} = pos * 0.5 + 0.5; gl_Position = vec4(pos, 0.0, 1.0); }}\n")));
        }
    }
    let (Some((vn, v)), Some((fnm, f))) = (vs, fs.or_else(|| Some(("depth only".into(), "void main() {}".into()))))
    else {
        return Err(format!("\"{title}\" has no vertex shader"));
    };
    let v = compile_glsl(&glsl(&vn, &v)?, Stage::Vertex, &mut varyings)
        .map_err(|e| format!("in vertex shader \"{vn}\":\n{e}"))?;
    let f = compile_glsl(&glsl(&fnm, &f)?, Stage::Fragment, &mut varyings)
        .map_err(|e| format!("in fragment shader \"{fnm}\":\n{e}"))?;
    Program::link(&title, vec![(Stage::Vertex, v), (Stage::Fragment, f)])
}
