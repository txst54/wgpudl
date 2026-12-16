//! Ordinary script functions as vertex transforms, fragment shaders and sampled passes.
use super::*;

pub struct Render {
    pub wgsl: String,
    pub inputs: Vec<Input>,
    pub textures: Vec<outputs::Read>,
    pub output: Option<outputs::Layout>,
}

impl Render {
    pub(crate) fn validate_limits(&self, limits: &wgpu::Limits) -> R<()> {
        if let Some(l) = &self.output {
            let count = l.formats.len() as u32;
            let bytes = count * 16;
            if count > limits.max_color_attachments || bytes > limits.max_color_attachment_bytes_per_sample {
                return err(format!(
                    "pass needs {count} attachments ({bytes} bytes per sample), device allows {} attachments and {} bytes",
                    limits.max_color_attachments, limits.max_color_attachment_bytes_per_sample
                ));
            }
        }
        let count = self.textures.iter().map(|r| r.layout.as_ref().map_or(1, |l| l.formats.len() as u32)).sum::<u32>();
        if count > limits.max_sampled_textures_per_shader_stage {
            return err(format!(
                "pass reads {count} textures, device allows {}",
                limits.max_sampled_textures_per_shader_stage
            ));
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct Options {
    pub camera: bool,
    pub bottom_left: bool,
    pub depth_only: bool,
    pub flat: BTreeSet<String>,
}

pub fn compile(
    stages: &[Rc<FnDef>],
    attrs: &[(String, T)],
    computed: &[Rc<FnDef>],
    options: &Options,
    get: Get,
) -> R<Render> {
    let mut g = generator(get, HashSet::new());
    g.textures = Some(vec![]);
    let (vertex, fragment) = match stages {
        [v] if options.depth_only => (Some(v), None),
        _ if options.depth_only => return err("a depth target needs just one vertex function"),
        [f] => (None, Some(f)),
        [v, f] => (Some(v), Some(f)),
        _ => return err("draw with one color function or a vertex function and a color function"),
    };
    g.output = outputs::Layout::from_return(fragment.and_then(|f| f.return_type.as_ref()))?;
    let attr = |name: &str| {
        attrs
            .iter()
            .position(|(n, _)| *n == crate::canonical(name))
            .ok_or_else(|| Error::new(0, format!("mesh has no attribute `{name}`")))
    };
    let pos = attr("pos")?;
    let mut needed = BTreeSet::from([pos]);
    let mut vary = BTreeSet::new();
    let vertex_args = |f: &FnDef| {
        f.params
            .iter()
            .map(|(n, _)| {
                let i = attr(n)?;
                Ok(x(format!("a_{}", attrs[i].0), attrs[i].1))
            })
            .collect::<R<Vec<_>>>()
    };
    for f in vertex.into_iter().chain(computed) {
        for (name, _) in &f.params {
            needed.insert(attr(name)?);
        }
    }
    let varying = |name: &str| computed.iter().position(|f| &*f.name == name);
    if let Some(f) = fragment {
        for (name, _) in &f.params {
            if varying(name).is_none() {
                let i = attr(name)?;
                needed.insert(i);
                vary.insert(i);
            }
        }
    }
    for name in &options.flat {
        if !computed.iter().any(|f| crate::canonical(&f.name) == *name) && !vary.contains(&attr(name)?) {
            return err(format!("flat attribute `{name}` must be a color function parameter"));
        }
    }
    for _ in 0..40 {
        g.changed = false;
        g.fragment = false;
        g.tmp = 0;
        g.known.clear();
        g.fns.iter_mut().for_each(|f| *f = None);
        let point =
            if let Some(v) = vertex { g.invoke(v, vertex_args(v)?, Some(0))? } else { x("a_pos", attrs[pos].1) };
        let projected = options.camera && point.t == T::V(3);
        let clip = match point.t {
            T::V(2) => "vec4f(point,0.0,1.0)",
            T::V(3) if projected => "U.viewProj * vec4f(point,1.0)",
            T::V(3) => "vec4f(point,1.0)",
            T::V(4) => "point",
            _ => return err("vertex functions return a vec2, vec3 or clip-space vec4"),
        };
        let mut values = vec![];
        for f in computed {
            let v = g.invoke(f, vertex_args(f)?, None)?;
            values.push(match v.t {
                T::I => x(v.to(T::F)?, T::F),
                T::F | T::V(_) => v,
                _ => return err(format!("varying `{}` must return a number or a vector", f.name)),
            });
        }
        let fs = if let Some(fragment) = fragment {
            let args = fragment
                .params
                .iter()
                .map(|(n, _)| {
                    if let Some(i) = varying(n) {
                        return Ok(x(format!("v.c{i}"), values[i].t));
                    }
                    let i = attr(n)?;
                    Ok(x(format!("v.p{i}"), attrs[i].1))
                })
                .collect::<R<Vec<_>>>()?;
            g.fragment = true;
            let color = g.invoke(fragment, args, Some(stages.len() - 1))?;
            let init = if g.frag_coord { "fragCoord=v.clip.xyz;" } else { "" };
            if let Some(layout) = &g.output {
                layout.fragment(&color.s, init)
            } else {
                let rgba = match color.t {
                    T::Record(_) | T::Array(_) => return err("declare a return type for a record or array pass"),
                    T::V(4) => color.s,
                    T::V(3) => format!("vec4f({},1.0)", color.s),
                    T::F | T::I => format!("vec4f(vec3f({}),1.0)", color.to(T::F)?),
                    _ => return err("color functions return a number, RGB or RGBA"),
                };
                format!("@fragment fn fs(v:Raster)->@location(0) vec4f {{{init}return {rgba};}}\n")
            }
        } else {
            String::new()
        };
        if g.changed {
            continue;
        }
        if !g.nears.is_empty() || !g.ragged.is_empty() {
            return err("neighbor queries require gpu for");
        }
        let mut src = String::from(HELP);
        if g.frag_coord {
            src += "var<private> fragCoord:vec3f;\n";
        }
        let mut fields = String::new();
        if projected {
            fields += "viewProj: mat4x4f, ";
        }
        let mut binding = 0;
        for (i, input) in g.inputs.iter().enumerate() {
            if input.written() {
                return err("render functions cannot modify lists; use gpu for before drawing");
            }
            match input.ty {
                T::L(_) => {
                    src +=
                        &format!("@group(0) @binding({binding}) var<storage,read> L{i}:array<{}>;\n", wgsl(input.ty));
                    binding += 1;
                }
                t => fields += &format!("u{i}: {}, ", wgsl(if t == T::B { T::F } else { t })),
            }
        }
        if !fields.is_empty() {
            src +=
                &format!("struct Uniforms {{ {fields} }}\n@group(0) @binding({binding}) var<uniform> U: Uniforms;\n");
            binding += 1;
        }
        let textures = g.textures.take().unwrap();
        for (i, read) in textures.iter().enumerate() {
            src += &read.declare(&mut g, i, &mut binding)?;
        }
        src += &g.record_types();
        for f in g.fns.iter().flatten() {
            src += f
        }
        let params = needed
            .iter()
            .enumerate()
            .map(|(j, &i)| format!("@location({j}) a_{}: {}", attrs[i].0, wgsl(attrs[i].1)))
            .collect::<Vec<_>>()
            .join(", ");
        src += "struct Raster { @builtin(position) clip: vec4f, ";
        let mut assignments = String::new();
        for (j, &i) in vary.iter().enumerate() {
            if options.flat.contains(&attrs[i].0) {
                src += "@interpolate(flat) ";
            }
            src += &format!("@location({j}) p{i}: {}, ", wgsl(attrs[i].1));
            if !options.bottom_left && attrs[i].0 == "uv" && attrs[pos].1 == T::V(2) {
                assignments += &format!("out.p{i}=vec2f(a_uv.x,1.0-a_uv.y);\n");
            } else {
                assignments += &format!("out.p{i}=a_{};\n", attrs[i].0);
            }
        }
        for (i, v) in values.iter().enumerate() {
            if options.flat.contains(&crate::canonical(&computed[i].name)) {
                src += "@interpolate(flat) ";
            }
            src += &format!("@location({}) c{i}: {}, ", vary.len() + i, wgsl(v.t));
            assignments += &format!("out.c{i} = {};\n", v.s);
        }
        if options.bottom_left {
            assignments += "out.clip.y = -out.clip.y;\n";
        }
        src+=&format!("}}\n@vertex fn vs({params})->Raster {{ var out:Raster; let point={}; out.clip={clip}; {assignments}return out; }}\n{fs}",point.s);
        return Ok(Render { wgsl: src, inputs: g.inputs, output: g.output, textures });
    }
    err("could not infer render function types")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gpu_math_keeps_native_mix_and_constant_angles() {
        let (p, _) = crate::lang::modules::link(
            "mix.gpu",
            "fn shade(uv: vec2) -> vec3 = mix(vec3(uv.x * pi), vec3(tau), uv.y)",
            &|_| None,
        )
        .unwrap();
        let stage = compile(
            &[p.fns[0].1.clone()],
            &[("pos".into(), T::V(2)), ("uv".into(), T::V(2))],
            &[],
            &Options { camera: false, bottom_left: false, depth_only: false, flat: BTreeSet::new() },
            &mut |_| unreachable!(),
        )
        .unwrap();
        assert!(stage.wgsl.contains("mix("));
        assert!(stage.inputs.is_empty());
    }

    #[test]
    fn check_limits_for_a_six_attachment_pass() {
        let (p, _) =
            crate::lang::modules::link("reservoirs.gpu", include_str!("../../tests/fixtures/reservoirs.gpu"), &|_| {
                None
            })
            .unwrap();
        let f = p.fns.iter().find(|(_, f)| &*f.name == "temporal").unwrap().1.clone();
        let stage = compile(
            &[f],
            &[("pos".into(), T::V(2)), ("uv".into(), T::V(2))],
            &[],
            &Options { camera: false, bottom_left: false, depth_only: false, flat: BTreeSet::new() },
            &mut |place| match place {
                Place::Global(i) => {
                    let d = p.fns.iter().find(|(k, _)| k == i).unwrap().1.clone();
                    Ok((V::Fn(Rc::new(Closure { def: d, caught: vec![], this: None })), T::Other))
                }
                _ => unreachable!(),
            },
        )
        .unwrap();
        assert_eq!(stage.output.as_ref().unwrap().formats.len(), 6);
        let mut limits =
            wgpu::Limits { max_color_attachments: 6, max_color_attachment_bytes_per_sample: 96, ..Default::default() };
        stage.validate_limits(&limits).unwrap();
        limits.max_color_attachment_bytes_per_sample = 32;
        assert!(stage.validate_limits(&limits).unwrap_err().msg.contains("96 bytes"));
        limits.max_color_attachment_bytes_per_sample = 96;
        limits.max_sampled_textures_per_shader_stage = 4;
        assert!(stage.validate_limits(&limits).unwrap_err().msg.contains("reads 6 textures"));
    }
}
