//! A typed pass has one logical result and one or more physical color attachments.
//! Build the encoder and decoder together so nested field order cannot drift.
use super::*;
use wgpu::TextureFormat as F;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Sample,
    Depth,
    History,
}

#[derive(PartialEq)]
pub(crate) struct Read {
    pub place: Place,
    pub mode: Mode,
    pub layout: Option<Layout>,
}

#[derive(Clone, PartialEq)]
pub(crate) struct Layout {
    pub ty: Type,
    pub formats: Vec<F>,
    lanes: Vec<Vec<String>>,
    decode: Decode,
}

#[derive(Clone, PartialEq)]
enum Decode {
    Value(T, String),
    Record(Vec<(Name, Decode)>),
    Array(Vec<Decode>),
}

impl Decode {
    fn expr(&self, g: &mut Gen) -> R<X> {
        match self {
            Self::Value(t, s) => Ok(x(s.clone(), *t)),
            Self::Record(fields) => {
                let values = fields.iter().map(|(n, d)| Ok((n.clone(), d.expr(g)?))).collect::<R<_>>()?;
                g.record(values)
            }
            Self::Array(items) => {
                let values = items.iter().map(|d| d.expr(g)).collect::<R<_>>()?;
                g.array(values)
            }
        }
    }
}

#[derive(Default)]
struct Packer {
    formats: Vec<F>,
    lanes: Vec<Vec<String>>,
}

impl Packer {
    fn component(&mut self, format: F, value: String) -> R<String> {
        let index = match self.formats.iter().enumerate().find(|(i, f)| **f == format && self.lanes[*i].len() < 4) {
            Some((i, _)) => i,
            None => {
                // Bound expansion even when a declaration contains a huge fixed array.
                if self.formats.len() >= 8 {
                    return err("pass output exceeds eight RGBA attachments");
                }
                self.formats.push(format);
                self.lanes.push(vec![]);
                self.formats.len() - 1
            }
        };
        let plane = &mut self.lanes[index];
        let key = format!("p{index}[{}]", plane.len());
        plane.push(value);
        Ok(key)
    }

    fn field(&mut self, ty: &Type, path: String) -> R<Decode> {
        let (t, s) = match ty {
            Type::Record(_, fields) => {
                return Ok(Decode::Record(
                    fields
                        .iter()
                        .enumerate()
                        .map(|(i, (n, t))| Ok((n.clone(), self.field(t, format!("{path}.field{i}"))?)))
                        .collect::<R<_>>()?,
                ))
            }
            Type::Array(t, Some(n)) => {
                let mut values = vec![];
                for i in 0..*n {
                    values.push(self.field(t, format!("{path}[{i}]"))?)
                }
                return Ok(Decode::Array(values));
            }
            Type::Array(_, None) => return err("pass outputs require fixed-size arrays"),
            Type::Named(n) => match &**n {
                "float" => (T::F, self.component(F::Rgba32Float, path)?),
                "int" => (T::I, self.component(F::Rgba32Sint, path)?),
                "bool" => {
                    (T::B, format!("({} != 0i)", self.component(F::Rgba32Sint, format!("select(0i,1i,{path})"))?))
                }
                "vec2" | "vec3" | "vec4" | "mat3" | "mat4" => {
                    let dim = n.as_bytes()[3] - b'0';
                    let matrix = n.starts_with("mat");
                    let t = if matrix { T::M(dim) } else { T::V(dim) };
                    let mut parts = vec![];
                    for i in 0..if matrix { dim * dim } else { dim } {
                        let value =
                            if matrix { format!("{path}[{}][{}]", i / dim, i % dim) } else { format!("{path}[{i}]") };
                        parts.push(self.component(F::Rgba32Float, value)?);
                    }
                    (t, format!("{}({})", wgsl(t), parts.join(",")))
                }
                _ => return err(format!("unsupported pass output type `{n}`")),
            },
        };
        Ok(Decode::Value(t, s))
    }
}

impl Layout {
    pub(crate) fn from_return(ty: Option<&Type>) -> R<Option<Self>> {
        let Some(ty @ (Type::Record(..) | Type::Array(..))) = ty else { return Ok(None) };
        let mut p = Packer::default();
        let decode = p.field(ty, "result".into())?;
        Ok(Some(Self { ty: ty.clone(), formats: p.formats, lanes: p.lanes, decode }))
    }

    // Shader cache checks only need the declared shape, not a newly generated codec.
    pub(crate) fn sampled_type(v: &V) -> Option<&Type> {
        match v {
            V::Fn(c) => c.def.return_type.as_ref().filter(|t| matches!(t, Type::Record(..) | Type::Array(..))),
            _ => v.downcast::<crate::gpu::TargetSpec>().and_then(|t| t.layout.as_ref()),
        }
    }

    pub(super) fn fragment(&self, value: &str, init: &str) -> String {
        let mut fields = String::new();
        let mut args = vec![];
        for (i, (f, values)) in self.formats.iter().zip(&self.lanes).enumerate() {
            let (ty, zero) = if *f == F::Rgba32Sint { ("vec4i", "0i") } else { ("vec4f", "0.0") };
            fields += &format!("@location({i}) plane{i}: {ty},");
            let mut values = values.clone();
            values.resize(4, zero.into());
            args.push(format!("{ty}({})", values.join(",")));
        }
        format!(
            "struct PassOutput {{ {fields} }}\n@fragment fn fs(v:Raster)->PassOutput {{\n{init}let result={value};\nreturn PassOutput({});\n}}\n",
            args.join(",")
        )
    }
}

impl Read {
    pub(crate) fn depth(&self) -> bool {
        self.mode == Mode::Depth
    }
    pub(crate) fn history(&self) -> bool {
        self.mode == Mode::History
    }
    pub(super) fn declare(&self, g: &mut Gen, id: usize, binding: &mut usize) -> R<String> {
        let Some(layout) = &self.layout else {
            let (tex, sampler) =
                if self.depth() { ("texture_depth_2d", "sampler_comparison") } else { ("texture_2d<f32>", "sampler") };
            let b = *binding;
            *binding += 2;
            return Ok(format!(
                "@group(0) @binding({b}) var img{id}:{tex};\n@group(0) @binding({}) var img{id}_smp:{sampler};\n",
                b + 1
            ));
        };
        let mut src = String::new();
        let mut loads = String::new();
        for (i, format) in layout.formats.iter().enumerate() {
            let elem = if *format == F::Rgba32Sint { "i32" } else { "f32" };
            src += &format!("@group(0) @binding({binding}) var img{id}_{i}:texture_2d<{elem}>;\n");
            *binding += 1;
            loads += &format!("let p{i}=textureLoad(img{id}_{i},xy,0);\n");
        }
        let decoded = layout.decode.expr(g)?;
        src += &format!("fn read{id}(uv:vec2f)->{} {{\nlet size=textureDimensions(img{id}_0,0);\n", wgsl(decoded.t));
        src += "let xy=clamp(vec2i(uv*vec2f(size)),vec2i(0),vec2i(size)-vec2i(1));\n";
        src += &format!("{loads}return {};\n}}\n", decoded.s);
        Ok(src)
    }
}

impl Gen<'_> {
    pub(super) fn read_pass(&mut self, n: &str, a: &Args) -> R<X> {
        if self.textures.is_none() {
            return err(format!("{n} is available in render functions"));
        }
        let (place, uv, mode, z) = match (n, a.pos.as_slice()) {
            ("previous", [uv]) => (Place::Previous, uv, Mode::Sample, None),
            ("previous", _) => return err("previous takes a vec2 coordinate"),
            ("history", [image, uv]) => {
                (self.place(image).ok_or_else(|| Error::new(0, "history needs a named pass"))?, uv, Mode::History, None)
            }
            ("history", _) => return err("history takes a named pass and a vec2"),
            ("sample", [image, uv]) | ("sample", [image, uv, _]) => {
                let z = a.pos.get(2);
                (
                    self.place(image).ok_or_else(|| Error::new(0, "sample needs a named image or function"))?,
                    uv,
                    if z.is_some() { Mode::Depth } else { Mode::Sample },
                    z,
                )
            }
            _ => return err("sample takes an image or pass function, a vec2 and optionally a depth reference"),
        };
        let layout = if mode == Mode::Depth {
            None
        } else if place == Place::Previous {
            self.output.clone()
        } else {
            Layout::from_return(Layout::sampled_type(&(self.get)(&place)?.0))?
        };
        let uv = self.expr(uv)?.to(T::V(2))?;
        let ty = layout.as_ref().map(|l| l.decode.expr(self).map(|x| x.t)).transpose()?;
        let read = Read { place, mode, layout };
        let textures = self.textures.as_mut().unwrap();
        let i = textures.iter().position(|r| r == &read).unwrap_or_else(|| {
            textures.push(read);
            textures.len() - 1
        });
        if let Some(z) = z {
            let z = self.expr(z)?.to(T::F)?;
            Ok(x(format!("textureSampleCompareLevel(img{i}, img{i}_smp, {uv}, {z})"), T::F))
        } else if let Some(t) = ty {
            Ok(x(format!("read{i}({uv})"), t))
        } else {
            Ok(x(format!("textureSampleLevel(img{i}, img{i}_smp, {uv}, 0.0)"), T::V(4)))
        }
    }
}
