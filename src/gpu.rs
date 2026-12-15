//! The GPU layer. Draws are recorded as commands, then encoded once per frame, so uploads, uniform
//! packing and pass merging happen in one place. Everything is cached by content or identity.
use crate::geo::Mesh;
use crate::host::Host;
use crate::math::*;
use crate::program::*;
use crate::shader::{Kind, TexKind, Ty};
use crate::value::*;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use wgpu::TextureFormat as F;

pub type G<T> = Result<T, String>;

// ---------------------------------------------------------------- resources scripts can hold

pub struct Tex {
    pub id: u64,
    pub tex: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub format: F,
    pub w: u32,
    pub h: u32,
    pub nearest: bool,
    pub repeat: bool,
}

/// Something to draw into: colour textures plus optional depth.
pub struct Target {
    pub id: u64,
    pub w: u32,
    pub h: u32,
    pub colors: Vec<Rc<Tex>>,
    pub depth: Option<Rc<Tex>>,
    pub clear: [f32; 4],
    samples: u32,
    msaa: Vec<wgpu::TextureView>,
}

/// `target(w, h, format:, count:, depth:)` before the device exists: created on first use.
pub struct TargetSpec {
    pub layout: Option<crate::lang::ast::Type>,
    pub id: u64,
    pub w: u32,
    pub h: u32,
    pub formats: Vec<F>,
    pub depth: bool,
    pub nearest: bool,
    pub clear: [f32; 4],
    pub made: RefCell<Option<Rc<Target>>>,
}
/// `buffer(n)`: zeroed GPU memory whose element type comes from the first shader that uses it.
pub struct Buf {
    pub id: u64,
    pub count: usize,
}
impl Drop for Buf {
    fn drop(&mut self) {
        dropped(self.id)
    }
}
/// `texture(data, w, h)` or an image file.
pub struct TexSpec {
    pub id: u64,
    pub data: TexData,
    pub nearest: bool,
    pub repeat: bool,
    pub flip: bool,
}
pub enum TexData {
    File(Rc<str>),
    List(Rc<List>, u32, u32),
}

macro_rules! native {
    ($t:ty, $k:literal, |$s:ident, $n:ident| $g:expr) => {
        impl Native for $t {
            fn kind(&self) -> &'static str {
                $k
            }
            fn get(&self, $n: &str) -> Option<V> {
                let $s = self;
                $g
            }
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
        }
    };
}
/// A single plane of a script pass, resolved lazily with the rest of its target.
pub(crate) struct Attachment(pub V, pub usize);
native!(Attachment, "attachment", |_s, _n| None);
native!(TargetSpec, "target", |s, n| match n {
    "width" => Some(V::Num(s.w as f64)),
    "height" => Some(V::Num(s.h as f64)),
    "size" => Some(V::v2_of(s.w as f64, s.h as f64)),
    _ => None,
});
native!(Buf, "buffer", |s, n| (n == "len").then(|| V::Num(s.count as f64)));
native!(TexSpec, "texture", |_s, _n| None);

/// A chain of render passes, wired by matching one shader's outputs to another's samplers.
pub struct Passes {
    pub list: Vec<PassDef>,
    state: RefCell<Option<PassState>>,
}
pub struct PassDef {
    pub label: String,
    pub programs: Vec<Vec<Rc<str>>>,
    pub size: Option<(u32, u32)>,
    pub depth: bool,
}
struct PassState {
    size: (u32, u32),
    passes: Vec<Wired>,
    flip: bool,
}
/// `targets` has two entries when some reader wants last frame's copy; none when the pass draws to the screen.
struct Wired {
    outputs: Vec<String>,
    targets: Vec<Rc<Target>>,
}
native!(Passes, "pass chain", |_s, _n| None);
impl Passes {
    pub fn new(list: Vec<PassDef>) -> Passes {
        Passes { list, state: RefCell::new(None) }
    }
}

// ---------------------------------------------------------------- draw parameters

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Look {
    pub depth: u8,
    pub cull: u8,
    pub blend: u8,
    pub topology: u8,
}

/// One draw, with every slot already looked up. `Nil` slots are filled in by the GPU layer.
pub struct Draw<'a> {
    pub program: usize,
    pub what: &'a V,
    pub slots: Vec<V>,
    pub opts: &'a [(Rc<str>, V)],
    pub to: Option<&'a V>,
}

enum Cmd {
    Zero(wgpu::Buffer),
    Clear(Rc<Target>),
    Draw {
        to: Rc<Target>,
        pipe: wgpu::RenderPipeline,
        groups: Vec<(u32, wgpu::BindGroup, Vec<u32>)>,
        vertex: Vec<wgpu::Buffer>,
        index: Option<wgpu::Buffer>,
        count: u32,
        instances: u32,
        viewport: Option<[f32; 4]>,
    },
    Dispatch {
        pipe: wgpu::ComputePipeline,
        groups: Vec<(u32, wgpu::BindGroup, Vec<u32>)>,
        n: [u32; 3],
    },
    Copy {
        from: wgpu::Buffer,
        to: wgpu::Buffer,
        size: u64,
    },
}

/// A readback in flight: 0 recorded, 1 mapping, 2 ready.
struct Read {
    staging: wgpu::Buffer,
    stride: u32,
    n: u8,
    kind: Kind,
    then: V,
    state: Rc<Cell<u8>>,
}
struct Ready(Rc<Cell<u8>>);
// map callbacks run on the thread that submitted the work
unsafe impl Send for Ready {}

struct ListBuf {
    buf: wgpu::Buffer,
    version: u64,
    frame: u64,
    count: usize,
    stride: u32,
    kind: Kind,
    n: u8,
    gpu_owned: bool,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct PipeKey {
    program: usize,
    look: Look,
    colors: Vec<F>,
    depth: Option<F>,
    samples: u32,
    attrs: Vec<(wgpu::VertexFormat, u32, bool)>,
    filter: Vec<bool>,
    flip: bool,
}

pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub programs: Vec<Program>,
    by_name: HashMap<(String, bool), usize>,
    pub screen: Option<Rc<Target>>,
    modules: HashMap<(usize, u8), wgpu::ShaderModule>,
    pipes: HashMap<PipeKey, (wgpu::RenderPipeline, Rc<Vec<wgpu::BindGroupLayout>>)>,
    compute: HashMap<(usize, Vec<bool>), (wgpu::ComputePipeline, Rc<Vec<wgpu::BindGroupLayout>>)>,
    groups: HashMap<(usize, Vec<u64>), (wgpu::BindGroup, u64)>,
    samplers: HashMap<(bool, bool, bool), wgpu::Sampler>,
    lists: HashMap<(u64, u32, Kind), ListBuf>,
    textures: HashMap<(u64, bool), (Rc<Tex>, u64)>,
    quad: Rc<Mesh>,
    cmds: Vec<Cmd>,
    cleared: HashSet<u64>,
    arena: Vec<u8>,
    arena_buf: wgpu::Buffer,
    arena_id: u64,
    frame: u64,
    blit: HashMap<(F, bool), wgpu::RenderPipeline>,
    filter32: bool,
    /// Rows of render targets follow GL (bottom first); flipped when shown.
    pub gl: bool,
    reads: Vec<Read>,
    /// Textures of the pass chain being run, by output name.
    wired: Vec<(String, Rc<Tex>)>,
}

impl std::hash::Hash for Kind {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        (*self as u8).hash(h)
    }
}

const ARENA: u64 = 1 << 20;

pub fn features(a: &wgpu::Adapter) -> wgpu::Features {
    a.features() & (wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::FLOAT32_BLENDABLE)
}

pub fn format_of(s: &str) -> Option<F> {
    Some(match s {
        "rgba8" => F::Rgba8Unorm,
        "rgba16f" => F::Rgba16Float,
        "rgba32f" => F::Rgba32Float,
        "rgba32u" => F::Rgba32Uint,
        "r32f" => F::R32Float,
        "r32u" => F::R32Uint,
        "rg32f" => F::Rg32Float,
        "r16f" => F::R16Float,
        "rg16f" => F::Rg16Float,
        "r8" => F::R8Unorm,
        "depth" => F::Depth32Float,
        _ => return None,
    })
}

impl Gpu {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Gpu {
        let arena_buf = Self::arena(&device, ARENA);
        let filter32 = device.features().contains(wgpu::Features::FLOAT32_FILTERABLE);
        Gpu {
            device,
            queue,
            programs: vec![],
            by_name: HashMap::new(),
            screen: None,
            modules: HashMap::new(),
            pipes: HashMap::new(),
            compute: HashMap::new(),
            groups: HashMap::new(),
            samplers: HashMap::new(),
            lists: HashMap::new(),
            textures: HashMap::new(),
            quad: Rc::new(crate::geo::screen_quad()),
            cmds: vec![],
            cleared: HashSet::new(),
            arena: vec![],
            arena_buf,
            arena_id: fresh_id(),
            frame: 0,
            blit: HashMap::new(),
            filter32,
            gl: false,
            reads: vec![],
            wired: vec![],
        }
    }
    fn arena(d: &wgpu::Device, size: u64) -> wgpu::Buffer {
        d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("uniforms"),
            size,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// Find or link the program made from these shader names.
    pub fn program(
        &mut self,
        names: &[&str],
        compute: bool,
        files: &dyn Fn(&str) -> Option<String>,
        spare: &[String],
    ) -> G<usize> {
        let key = (names.join("\u{1}"), compute);
        if let Some(i) = self.by_name.get(&key) {
            return Ok(*i);
        }
        #[cfg(feature = "compiler")]
        {
            let p = load(names, compute, files, spare)?;
            let i = self.add_program(key.0, compute, p);
            return Ok(i);
        }
        #[cfg(not(feature = "compiler"))]
        {
            let _ = (files, spare);
            Err(format!("shader \"{}\" was not compiled into this build", names.join(" + ")))
        }
    }
    pub fn add_program(&mut self, key: String, compute: bool, p: Program) -> usize {
        self.gl |= p.gl;
        self.programs.push(p);
        self.by_name.insert((key, compute), self.programs.len() - 1);
        self.programs.len() - 1
    }

    // ------------------------------------------------------------ textures and targets

    fn make_tex(
        &self,
        w: u32,
        h: u32,
        format: F,
        samples: u32,
        extra: wgpu::TextureUsages,
    ) -> (wgpu::Texture, wgpu::TextureView) {
        let t = self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: samples,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: extra,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let v = t.create_view(&Default::default());
        (t, v)
    }
    fn make_target(
        &self,
        w: u32,
        h: u32,
        formats: &[F],
        depth: bool,
        samples: u32,
        nearest: bool,
        clear: [f32; 4],
    ) -> Rc<Target> {
        use wgpu::TextureUsages as U;
        let wrap = |(tex, view): (wgpu::Texture, wgpu::TextureView), format| {
            Rc::new(Tex { id: fresh_id(), tex, view, format, w, h, nearest, repeat: false })
        };
        let readable = U::RENDER_ATTACHMENT | U::TEXTURE_BINDING | U::COPY_SRC;
        let colors = formats.iter().map(|f| wrap(self.make_tex(w, h, *f, 1, readable), *f)).collect();
        let msaa = if samples > 1 {
            formats.iter().map(|f| self.make_tex(w, h, *f, samples, U::RENDER_ATTACHMENT).1).collect()
        } else {
            vec![]
        };
        let depth = depth.then(|| {
            wrap(
                self.make_tex(
                    w,
                    h,
                    F::Depth32Float,
                    samples,
                    if samples > 1 { U::RENDER_ATTACHMENT } else { readable },
                ),
                F::Depth32Float,
            )
        });
        Rc::new(Target { id: fresh_id(), w, h, colors, depth, clear, samples, msaa })
    }
    pub fn resize(&mut self, w: u32, h: u32, antialias: bool) {
        if self.screen.as_ref().is_some_and(|s| s.w == w && s.h == h && (s.samples > 1) == antialias) {
            return;
        }
        self.screen =
            Some(self.make_target(w, h, &[F::Rgba8Unorm], true, if antialias { 4 } else { 1 }, false, [0.0; 4]));
    }
    fn target(&mut self, v: Option<&V>, host: &Host) -> G<Rc<Target>> {
        match v {
            None => {
                let s = self.screen.clone().ok_or("no screen")?;
                Ok(s)
            }
            Some(v) => {
                let Some(t) = v.downcast::<TargetSpec>() else {
                    return Err(format!("`to` needs a target(...), got {}", v.kind()));
                };
                let _ = host;
                if t.made.borrow().is_none() {
                    *t.made.borrow_mut() = Some(self.make_target(t.w, t.h, &t.formats, t.depth, 1, t.nearest, t.clear))
                }
                Ok(t.made.borrow().clone().unwrap())
            }
        }
    }

    fn texture(&mut self, v: &V, kind: TexKind, host: &Host) -> G<Rc<Tex>> {
        if let Some(Attachment(image, index)) = v.downcast::<Attachment>() {
            let t = self.target(Some(image), host)?;
            return t.colors.get(*index).cloned().ok_or("missing pass attachment".into());
        }
        if let Some(t) = v.downcast::<TargetSpec>() {
            let t = self.target(Some(v), host).map(|r| (r, t))?.0;
            return if kind == TexKind::Depth || t.colors.is_empty() {
                t.depth.clone().ok_or("this target has no depth".into())
            } else {
                Ok(t.colors[0].clone())
            };
        }
        let (id, ver, nearest, repeat) = match v {
            V::List(l) => (l.id, l.version.get(), true, false),
            _ => match v.downcast::<TexSpec>() {
                Some(t) => {
                    (t.id, if let TexData::List(l, ..) = &t.data { l.version.get() } else { 0 }, t.nearest, t.repeat)
                }
                None => return Err(format!("expected a texture, got {}", v.kind())),
            },
        };
        let uint = kind == TexKind::Uint;
        if let Some((t, ver0)) = self.textures.get(&(id, uint)) {
            if *ver0 == ver {
                return Ok(t.clone());
            }
        }
        let upload = |list: &List, w: u32, h: u32| {
            let d = list.data.borrow();
            let n = (w * h * 4) as usize;
            let mut b = vec![0u8; n * 4];
            let mut put = |i: usize, x: f64| {
                if i < n {
                    b[i * 4..i * 4 + 4].copy_from_slice(&if uint {
                        (x as i64 as u32).to_le_bytes()
                    } else {
                        (x as f32).to_le_bytes()
                    })
                }
            };
            match &*d {
                Items::Nums(v) => {
                    for (i, x) in v.iter().enumerate() {
                        put(i, *x)
                    }
                }
                Items::Vecs(_, v) => {
                    for (i, x) in v.iter().enumerate() {
                        put(i, *x as f64)
                    }
                }
                Items::Any(_) => return Err("texture data should be a list of numbers or vectors".to_string()),
            }
            Ok((w, h, if uint { F::Rgba32Uint } else { F::Rgba32Float }, b))
        };
        let (w, h, format, bytes) = match v {
            // a bare list becomes the smallest square texture that holds it, four numbers to a texel
            V::List(l) => {
                let n = match &*l.data.borrow() {
                    Items::Vecs(n, v) => v.len().max(*n as usize),
                    d => d.len(),
                };
                let s = ((n as f64 / 4.0).ceil().sqrt().ceil() as u32).max(1);
                upload(l, s, s)?
            }
            _ => match &v.downcast::<TexSpec>().unwrap().data {
                TexData::List(l, w, h) => upload(l, *w, *h)?,
                TexData::File(f) => {
                    let (w, h, px) = host.images.get(&**f).ok_or_else(|| format!("image \"{f}\" is not loaded"))?;
                    let mut b = px.to_vec();
                    if v.downcast::<TexSpec>().unwrap().flip {
                        let r = (*w * 4) as usize;
                        b = b.chunks(r).rev().flatten().copied().collect()
                    }
                    (*w, *h, F::Rgba8Unorm, b)
                }
            },
        };
        let (tex, view) =
            self.make_tex(w, h, format, 1, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
        self.queue.write_texture(
            tex.as_image_copy(),
            &bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * format.block_copy_size(None).unwrap()),
                rows_per_image: None,
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        let t = Rc::new(Tex { id: fresh_id(), tex, view, format, w, h, nearest, repeat });
        self.textures.insert((id, uint), (t.clone(), ver));
        Ok(t)
    }
    fn sampler(&mut self, nearest: bool, repeat: bool, comparison: bool) -> wgpu::Sampler {
        let d = &self.device;
        self.samplers
            .entry((nearest, repeat, comparison))
            .or_insert_with(|| {
                let f = if nearest { wgpu::FilterMode::Nearest } else { wgpu::FilterMode::Linear };
                let a = if repeat { wgpu::AddressMode::Repeat } else { wgpu::AddressMode::ClampToEdge };
                d.create_sampler(&wgpu::SamplerDescriptor {
                    address_mode_u: a,
                    address_mode_v: a,
                    address_mode_w: a,
                    mag_filter: f,
                    min_filter: f,
                    compare: comparison.then_some(wgpu::CompareFunction::LessEqual),
                    ..Default::default()
                })
            })
            .clone()
    }

    // ------------------------------------------------------------ buffers

    /// Upload a list (or find its GPU copy). `stride`/`kind`/`n` describe one element as the shader sees it.
    fn list(&mut self, v: &V, ty: &Ty, stride: u32, usage: Use) -> G<(wgpu::Buffer, u32, u8, Kind, usize, u64)> {
        let (kind, n) = match ty {
            Ty::Scalar { kind, n } => (*kind, *n),
            _ => (Kind::F32, 0),
        };
        let (id, version, list) = match v {
            V::List(l) => (l.id, l.version.get(), Some(l)),
            _ => match v.downcast::<Buf>() {
                Some(b) => (b.id, 0, None),
                None => return Err(format!("expected a list or buffer, got {}", v.kind())),
            },
        };
        // memory written on the GPU wins over other layouts of the same list
        let owned = self.lists.iter().find(|(k, b)| k.0 == id && b.gpu_owned && b.version == version).map(|(k, _)| *k);
        let key = match (owned, usage) {
            (Some(k), Use::Vertex) => k,
            _ => (id, stride, kind),
        };
        let frame = self.frame;
        let writable = usage == Use::Written;
        if let Some(b) = self.lists.get_mut(&key) {
            if b.version == version || list.is_none() {
                b.frame = frame;
                b.gpu_owned |= writable;
                return Ok((
                    b.buf.clone(),
                    b.stride,
                    b.n,
                    b.kind,
                    b.count,
                    (key.0 << 8) ^ b.version ^ ((stride as u64) << 40),
                ));
            }
        }
        let (bytes, count) = match list {
            Some(l) => pack(&l.data.borrow(), ty, stride)?,
            None => {
                let c = v.downcast::<Buf>().unwrap().count;
                (vec![], c)
            }
        };
        let size = ((count * stride as usize) as u64).max(16).next_multiple_of(4);
        use wgpu::BufferUsages as B;
        // reuse the allocation unless this frame's commands still refer to it
        let fit = self
            .lists
            .get(&key)
            .filter(|b| b.frame != frame && b.buf.size() >= size && b.buf.size() < size * 4)
            .map(|b| b.buf.clone());
        let buf = fit.unwrap_or_else(|| {
            self.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size,
                usage: B::VERTEX | B::INDEX | B::STORAGE | B::COPY_DST | B::COPY_SRC | B::INDIRECT,
                mapped_at_creation: false,
            })
        });
        let from = list.map_or(0, |l| l.from.replace(0));
        match self
            .lists
            .iter()
            .find(|(k, b)| from != 0 && k.0 == from && k.1 == stride && b.gpu_owned)
            .map(|(_, b)| b.buf.clone())
        {
            Some(old) => self.cmds.push(Cmd::Copy { size: old.size().min(buf.size()), from: old, to: buf.clone() }),
            None => {
                if !bytes.is_empty() {
                    self.queue.write_buffer(&buf, 0, &bytes)
                }
            }
        }
        self.lists
            .insert(key, ListBuf { buf: buf.clone(), version, frame, count, stride, kind, n, gpu_owned: writable });
        Ok((buf, stride, n, kind, count, (key.0 << 8) ^ version ^ ((stride as u64) << 40)))
    }

    // ------------------------------------------------------------ binding

    /// Fill a slot the script left alone: camera matrices, time, resolution, an identity model matrix.
    fn auto(&self, name: &str, size: (u32, u32), gl: bool, host: &Host) -> Option<V> {
        let cam = || host.camera.as_ref();
        // GL shaders get GL projections; WGSL expects depth in 0..1
        let fix = |m: M4| {
            if gl {
                m
            } else {
                let mut z = ID4;
                z[10] = 0.5;
                z[14] = 0.5;
                mul4(&z, &m)
            }
        };
        Some(match crate::canonical(name).as_str() {
            "view" | "viewmatrix" | "viewmat" => V::m4(cam()?.view()),
            "proj" | "projection" | "projmatrix" | "projectionmatrix" | "projmat" => V::m4(fix(cam()?.proj())),
            "viewproj" | "vp" | "viewprojection" => V::m4(mul4(&fix(cam()?.proj()), &cam()?.view())),
            "viewinv" | "invview" | "inverseview" => V::m4(inverse4(&cam()?.view())),
            "projinv" | "invproj" | "inverseproj" => V::m4(inverse4(&fix(cam()?.proj()))),
            "viewprojinv" | "invviewproj" => V::m4(inverse4(&mul4(&fix(cam()?.proj()), &cam()?.view()))),
            "eye" | "eyepos" | "campos" | "camerapos" | "cameraposition" | "viewpos" => V::v3_of(cam()?.eye.get()),
            "world" | "model" | "modelmatrix" | "worldmatrix" => V::m4(ID4),
            "time" => V::Num(host.time),
            "dt" | "deltatime" => V::Num(host.dt),
            "frame" | "framecount" => V::Num(host.frame),
            "resolution" | "res" | "screensize" | "viewportsize" => V::v2_of(size.0 as f64, size.1 as f64),
            "mouse" | "mousepos" => V::v2_of(host.mouse.x, host.mouse.y),
            _ => return None,
        })
    }

    fn bind(&mut self, prog: usize, slots: &[V], size: (u32, u32), host: &Host) -> G<Bound> {
        let p = std::mem::replace(
            &mut self.programs[prog],
            Program {
                name: String::new(),
                vertex: None,
                fragment: None,
                compute: None,
                slots: vec![],
                blocks: vec![],
                stages: HashMap::new(),
                gl: false,
            },
        );
        let r = self.bind_with(&p, prog, slots, size, host);
        self.programs[prog] = p;
        r
    }
    fn bind_with(&mut self, p: &Program, _prog: usize, slots: &[V], size: (u32, u32), host: &Host) -> G<Bound> {
        let base: Vec<usize> = p
            .blocks
            .iter()
            .map(|b| {
                let o = self.arena.len().next_multiple_of(256);
                self.arena.resize(o + b.size as usize, 0);
                o
            })
            .collect();
        let mut res: Vec<(u32, u32, Bind, u64)> =
            p.blocks.iter().map(|b| (b.group, b.slot, Bind::Uniform(b.size), self.arena_id)).collect();
        let mut filter = vec![];
        let mut used: Vec<Option<Rc<Tex>>> = vec![None; p.slots.len()];
        for (i, s) in p.slots.iter().enumerate() {
            if matches!(s.places[0], Place::Attr { .. }) {
                continue;
            }
            let auto;
            let mut v = &slots[i];
            if matches!(v, V::Nil) && !matches!(s.places[0], Place::Sampler { .. }) {
                if let Some((_, t)) = matches!(s.places[0], Place::Texture { .. })
                    .then(|| self.wired.iter().find(|w| crate::canonical(&w.0) == crate::canonical(&s.name)))
                    .flatten()
                {
                    used[i] = Some(t.clone());
                } else {
                    auto = self.auto(&s.name, size, p.gl, host).ok_or_else(|| {
                        format!("\"{}\" needs `{}`, which the script does not define", p.name, s.name)
                    })?;
                    v = &auto;
                }
            }
            for pl in &s.places {
                match pl {
                    Place::Field { block, offset, ty } => {
                        let at = base[*block] + *offset as usize;
                        let end = base[*block] + p.blocks[*block].size as usize;
                        write(ty, v, &mut self.arena[at..end])
                            .map_err(|e| format!("`{}` in \"{}\": {e}", s.name, p.name))?;
                    }
                    Place::Storage { group, slot, ty, writable } => {
                        let (el, stride) = match ty {
                            Ty::Array { of, stride, .. } => ((**of).clone(), *stride),
                            t => (t.clone(), size_of(t)),
                        };
                        let wrapped; // a lone struct is a one-element array
                        let v = if matches!(v, V::Map(_) | V::Obj(_)) {
                            wrapped = V::list(vec![v.clone()]);
                            &wrapped
                        } else {
                            v
                        };
                        let (b, .., id) = self
                            .list(v, &el, stride, if *writable { Use::Written } else { Use::Read })
                            .map_err(|e| format!("`{}` in \"{}\": {e}", s.name, p.name))?;
                        res.push((*group, *slot, Bind::Storage(b, *writable), id));
                    }
                    Place::Texture { group, slot, dim, kind, multisampled } => {
                        let t = match &used[i] {
                            Some(t) => t.clone(),
                            None => self
                                .texture(v, *kind, host)
                                .map_err(|e| format!("`{}` in \"{}\": {e}", s.name, p.name))?,
                        };
                        let soft = self.filterable(t.format);
                        filter.push(soft);
                        res.push((*group, *slot, Bind::Texture(t.clone(), *dim, *kind, *multisampled, soft), t.id));
                        used[i] = Some(t);
                    }
                    Place::Image { group, slot, format, dim, access } => {
                        let t = self.texture(v, TexKind::Float, host)?;
                        res.push((*group, *slot, Bind::Image(t.clone(), *format, *dim, *access), t.id));
                    }
                    Place::Sampler { group, slot, comparison, of } => {
                        let (mut nearest, mut repeat) = (false, false);
                        if let Some(t) = of.and_then(|k| used[k].as_ref()) {
                            nearest = t.nearest || !self.filterable(t.format);
                            repeat = t.repeat
                        }
                        if let V::Str(w) = v {
                            nearest = w.contains("nearest");
                            repeat = w.contains("repeat")
                        }
                        // a plain WGSL sampler next to unfilterable textures must not filter
                        if of.is_none()
                            && !comparison
                            && used
                                .iter()
                                .flatten()
                                .any(|t| !self.filterable(t.format) && !t.format.is_depth_stencil_format())
                        {
                            nearest = true
                        }
                        let smp = self.sampler(nearest, repeat, *comparison);
                        filter.push(nearest);
                        res.push((
                            *group,
                            *slot,
                            Bind::Sampler(smp, nearest, *comparison),
                            1 << 60 | (nearest as u64) << 2 | (repeat as u64) << 1 | *comparison as u64,
                        ));
                    }
                    Place::Attr { .. } => unreachable!(),
                }
            }
        }
        res.sort_by_key(|r| (r.0, r.1));
        Ok(Bound { res, filter, base, blocks: p.blocks.clone() })
    }
    fn filterable(&self, f: F) -> bool {
        match f {
            F::R32Float | F::Rg32Float | F::Rgba32Float => self.filter32,
            F::Rgba32Uint | F::R32Uint | F::Rgba32Sint => false,
            _ => true,
        }
    }

    fn layouts(&self, p: &Program, b: &Bound) -> Vec<wgpu::BindGroupLayout> {
        let n = b.res.iter().map(|r| r.0 + 1).max().unwrap_or(0);
        (0..n)
            .map(|g| {
                let entries: Vec<_> = b
                    .res
                    .iter()
                    .filter(|r| r.0 == g)
                    .map(|(g, s, r, _)| wgpu::BindGroupLayoutEntry {
                        binding: *s,
                        visibility: p.stages[&(*g, *s)],
                        count: None,
                        ty: match r {
                            Bind::Uniform(size) => wgpu::BindingType::Buffer {
                                ty: wgpu::BufferBindingType::Uniform,
                                has_dynamic_offset: true,
                                min_binding_size: std::num::NonZeroU64::new(*size as u64),
                            },
                            Bind::Storage(_, w) => wgpu::BindingType::Buffer {
                                ty: wgpu::BufferBindingType::Storage { read_only: !w },
                                has_dynamic_offset: false,
                                min_binding_size: None,
                            },
                            Bind::Texture(_, dim, kind, ms, soft) => wgpu::BindingType::Texture {
                                view_dimension: *dim,
                                multisampled: *ms,
                                sample_type: match kind {
                                    TexKind::Float => wgpu::TextureSampleType::Float { filterable: *soft },
                                    TexKind::Sint => wgpu::TextureSampleType::Sint,
                                    TexKind::Uint => wgpu::TextureSampleType::Uint,
                                    TexKind::Depth => wgpu::TextureSampleType::Depth,
                                },
                            },
                            Bind::Image(_, format, dim, access) => wgpu::BindingType::StorageTexture {
                                access: *access,
                                format: *format,
                                view_dimension: *dim,
                            },
                            Bind::Sampler(_, nearest, cmp) => wgpu::BindingType::Sampler(if *cmp {
                                wgpu::SamplerBindingType::Comparison
                            } else if *nearest {
                                wgpu::SamplerBindingType::NonFiltering
                            } else {
                                wgpu::SamplerBindingType::Filtering
                            }),
                        },
                    })
                    .collect();
                self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some(&p.name),
                    entries: &entries,
                })
            })
            .collect()
    }
    fn bind_groups(
        &mut self,
        layouts: &Rc<Vec<wgpu::BindGroupLayout>>,
        b: &Bound,
    ) -> Vec<(u32, wgpu::BindGroup, Vec<u32>)> {
        let frame = self.frame;
        (0..layouts.len() as u32)
            .map(|g| {
                let mut key: Vec<u64> = vec![g as u64];
                key.extend(b.res.iter().filter(|r| r.0 == g).map(|r| r.3));
                let k = (Rc::as_ptr(layouts) as usize, key);
                let offs = b
                    .res
                    .iter()
                    .filter(|r| r.0 == g && matches!(r.2, Bind::Uniform(_)))
                    .map(|r| b.base[b.blocks.iter().position(|x| x.group == g && x.slot == r.1).unwrap()] as u32)
                    .collect();
                let (dev, arena) = (&self.device, &self.arena_buf);
                let e = self.groups.entry(k).or_insert_with(|| {
                    let entries: Vec<_> = b
                        .res
                        .iter()
                        .filter(|r| r.0 == g)
                        .map(|(_, s, r, _)| wgpu::BindGroupEntry {
                            binding: *s,
                            resource: match r {
                                Bind::Uniform(size) => wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                    buffer: arena,
                                    offset: 0,
                                    size: std::num::NonZeroU64::new(*size as u64),
                                }),
                                Bind::Storage(x, _) => x.as_entire_binding(),
                                Bind::Texture(t, ..) | Bind::Image(t, ..) => {
                                    wgpu::BindingResource::TextureView(&t.view)
                                }
                                Bind::Sampler(s, ..) => wgpu::BindingResource::Sampler(s),
                            },
                        })
                        .collect();
                    (
                        dev.create_bind_group(&wgpu::BindGroupDescriptor {
                            label: None,
                            layout: &layouts[g as usize],
                            entries: &entries,
                        }),
                        frame,
                    )
                });
                e.1 = frame;
                (g, e.0.clone(), offs)
            })
            .collect()
    }
    fn module(&mut self, prog: usize, stage: u8) -> wgpu::ShaderModule {
        let p = &self.programs[prog];
        let m = match stage {
            0 => &p.vertex,
            1 => &p.fragment,
            _ => &p.compute,
        }
        .as_ref()
        .unwrap();
        self.modules
            .entry((prog, stage))
            .or_insert_with(|| {
                self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some(&p.name),
                    source: wgpu::ShaderSource::Wgsl(m.wgsl.as_str().into()),
                })
            })
            .clone()
    }
    fn pipeline_layout(&self, l: &[wgpu::BindGroupLayout]) -> wgpu::PipelineLayout {
        let l: Vec<_> = l.iter().map(Some).collect();
        self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &l,
            immediate_size: 0,
        })
    }

    // ------------------------------------------------------------ recording

    pub fn draw(&mut self, d: Draw, host: &Host) -> G<()> {
        let to = self.target(d.to, host)?;
        self.draw_to(d, to, host)
    }
    fn draw_to(&mut self, d: Draw, to: Rc<Target>, host: &Host) -> G<()> {
        let opt = |n: &str| d.opts.iter().find(|o| &*o.0 == n).map(|o| &o.1);
        // what to draw: a mesh, a vertex count, or the whole screen
        let quad = self.quad.clone();
        let (mesh, mut count): (Option<&Mesh>, u32) = match d.what {
            V::Num(n) => (None, *n as u32),
            V::Str(s) if &**s == "screen" => (Some(&quad), 6),
            v => match v.downcast::<Mesh>() {
                Some(m) => (Some(m), m.count() as u32),
                None => return Err(format!("cannot draw {}: give a mesh, `screen` or a vertex count", v.kind())),
            },
        };
        let flat = mesh.is_some_and(|m| m.screen);
        let word = |n: &str, d: &'static [&'static str], def: u8| -> G<u8> {
            match opt(n) {
                None => Ok(def),
                Some(V::Bool(b)) => Ok(*b as u8),
                Some(V::Str(s)) => d
                    .iter()
                    .position(|x| *x == &**s)
                    .map(|i| i as u8)
                    .ok_or_else(|| format!("`{n}` is one of {}", d.join(", "))),
                Some(v) => Err(format!("`{n}` cannot be {}", v.kind())),
            }
        };
        let mut look = Look {
            depth: word("depth", &["off", "on", "test", "equal", "always"], !flat as u8)?,
            cull: word("cull", &["none", "back", "front"], !flat as u8)?,
            blend: word("blend", &["none", "alpha", "add", "premultiplied", "multiply"], 0)?,
            topology: match mesh.map_or("triangles", |m| m.topology) {
                "lines" => 1,
                "points" => 2,
                "strip" => 3,
                _ => 0,
            },
        };
        if opt("topology").is_some() {
            look.topology = word("topology", &["triangles", "lines", "points", "strip"], 0)?
        }
        if to.depth.is_none() {
            look.depth = 0
        }

        // vertex inputs, in shader order
        let attrs: Vec<(usize, u32, Kind, u8, String)> = self.programs[d.program]
            .slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                if let Place::Attr { location, kind, n } = s.places[0] {
                    Some((i, location, kind, n, s.name.clone()))
                } else {
                    None
                }
            })
            .collect();
        let (mut vertex, mut layout, mut instances) = (vec![], vec![], opt("count").and_then(V::num).map(|n| n as u32));
        let mut verts = None;
        for (i, _, kind, n, name) in &attrs {
            let mut given = d.slots[*i].clone();
            let mut each = !matches!(given, V::Nil); // per instance
            let mut constant = false;
            match &given {
                V::Nil => {
                    given = mesh.and_then(|m| m.attr(name)).ok_or_else(|| {
                        format!(
                            "\"{}\" needs a vertex attribute `{name}`, which {} does not have",
                            self.programs[d.program].name,
                            if mesh.is_some() { "this mesh" } else { "a bare vertex count" }
                        )
                    })?
                }
                V::List(l) => {
                    if mesh.is_none() && l.data.borrow().len() == count as usize {
                        each = false
                    }
                }
                V::Native(_) => {}
                v => {
                    given = V::list(vec![v.clone()]);
                    constant = true
                }
            }
            let width = match &given {
                V::List(l) => match &*l.data.borrow() {
                    Items::Vecs(m, _) => *m,
                    Items::Any(v) if matches!(v.first(), Some(V::Quat(_))) => 4,
                    _ => {
                        if *n > 1 {
                            *n
                        } else {
                            1
                        }
                    }
                },
                _ => *n,
            };
            let (b, stride, m, kind, len, _) = self
                .list(&given, &Ty::Scalar { kind: *kind, n: width }, width as u32 * 4, Use::Vertex)
                .map_err(|e| format!("attribute `{name}`: {e}"))?;
            use wgpu::VertexFormat as X;
            let f = match (kind, m.max(1)) {
                (Kind::F32, 1) => X::Float32,
                (Kind::F32, 2) => X::Float32x2,
                (Kind::F32, 3) => X::Float32x3,
                (Kind::F32, _) => X::Float32x4,
                (Kind::U32, 1) => X::Uint32,
                (Kind::U32, 2) => X::Uint32x2,
                (Kind::U32, 3) => X::Uint32x3,
                (Kind::U32, _) => X::Uint32x4,
                (Kind::I32, 1) => X::Sint32,
                (Kind::I32, 2) => X::Sint32x2,
                (Kind::I32, 3) => X::Sint32x3,
                (Kind::I32, _) => X::Sint32x4,
            };
            if each && !constant {
                instances = Some(instances.map_or(len as u32, |x| x.min(len as u32)))
            } else if !constant {
                verts = Some(len as u32)
            }
            layout.push((f, if constant { 0 } else { stride }, each));
            vertex.push(b);
        }
        let index = match mesh {
            Some(m) => m.index.borrow().clone(),
            None => opt("index").and_then(|v| if let V::List(l) = v { Some(l.clone()) } else { None }),
        };
        let index = match index {
            Some(l) => {
                let r = self.list(&V::List(l), &Ty::Scalar { kind: Kind::U32, n: 1 }, 4, Use::Read)?;
                count = (r.4 * r.2.max(1) as usize) as u32;
                Some(r.0)
            }
            None => {
                if let (Some(v), true) = (verts, mesh.is_some()) {
                    count = v
                }
                None
            }
        };
        if count == 0 || instances == Some(0) {
            self.start(&to, opt("clear"), host);
            return Ok(());
        }

        let b = self.bind(d.program, &d.slots, (to.w, to.h), host)?;
        let key = PipeKey {
            program: d.program,
            look,
            colors: to.colors.iter().map(|c| c.format).collect(),
            depth: to.depth.as_ref().map(|d| d.format),
            samples: to.samples,
            attrs: layout,
            filter: b.filter.clone(),
            flip: self.gl,
        };
        if !self.pipes.contains_key(&key) {
            let layouts = Rc::new(self.layouts(&self.programs[d.program], &b));
            let pipe = self.pipeline(&key, &layouts, &attrs.iter().map(|a| a.1).collect::<Vec<_>>());
            self.pipes.insert(key.clone(), (pipe, layouts));
        }
        let (pipe, layouts) = self.pipes[&key].clone();
        let groups = self.bind_groups(&layouts, &b);
        self.start(&to, opt("clear"), host);
        let viewport = match opt("viewport") {
            Some(V::Vec(4, v)) => Some(if self.gl { [v[0], to.h as f32 - v[1] - v[3], v[2], v[3]] } else { *v }),
            Some(v) => return Err(format!("`viewport` is (x, y, width, height), got {}", v.kind())),
            None => None,
        };
        self.cmds.push(Cmd::Draw {
            to,
            pipe,
            groups,
            vertex,
            index,
            count,
            instances: instances.unwrap_or(1),
            viewport,
        });
        Ok(())
    }
    /// Clear a target the first time a frame touches it, or whenever a draw asks for it.
    fn start(&mut self, to: &Rc<Target>, ask: Option<&V>, host: &Host) {
        let first = self.cleared.insert(to.id);
        let screen = self.screen.as_ref().is_some_and(|s| s.id == to.id);
        match ask {
            Some(V::Bool(false)) => {}
            None if !first => {}
            _ => {
                let mut c = if screen { host.clear } else { to.clear };
                if let Some(v) = ask.and_then(V::v4) {
                    c = v
                }
                // the target is shared; carry the colour in a shallow copy
                let t = Target {
                    id: to.id,
                    w: to.w,
                    h: to.h,
                    colors: to.colors.clone(),
                    depth: to.depth.clone(),
                    clear: c,
                    samples: to.samples,
                    msaa: to.msaa.clone(),
                };
                self.cmds.push(Cmd::Clear(Rc::new(t)));
            }
        }
    }
    fn pipeline(&mut self, k: &PipeKey, layouts: &[wgpu::BindGroupLayout], locations: &[u32]) -> wgpu::RenderPipeline {
        let (vs, fs) =
            (self.module(k.program, 0), self.programs[k.program].fragment.is_some().then(|| self.module(k.program, 1)));
        let p = &self.programs[k.program];
        let attrs: Vec<[wgpu::VertexAttribute; 1]> = k
            .attrs
            .iter()
            .zip(locations)
            .map(|(a, l)| [wgpu::VertexAttribute { format: a.0, offset: 0, shader_location: *l }])
            .collect();
        let buffers: Vec<_> = k
            .attrs
            .iter()
            .zip(&attrs)
            .map(|(a, at)| {
                Some(wgpu::VertexBufferLayout {
                    array_stride: a.1 as u64,
                    step_mode: if a.2 { wgpu::VertexStepMode::Instance } else { wgpu::VertexStepMode::Vertex },
                    attributes: at,
                })
            })
            .collect();
        use wgpu::{BlendComponent as C, BlendFactor as B, BlendOperation as O};
        let c = |s, d| C { src_factor: s, dst_factor: d, operation: O::Add };
        let blend = match k.look.blend {
            1 => Some(wgpu::BlendState {
                color: c(B::SrcAlpha, B::OneMinusSrcAlpha),
                alpha: c(B::One, B::OneMinusSrcAlpha),
            }),
            2 => Some(wgpu::BlendState { color: c(B::SrcAlpha, B::One), alpha: c(B::One, B::One) }),
            3 => {
                Some(wgpu::BlendState { color: c(B::One, B::OneMinusSrcAlpha), alpha: c(B::One, B::OneMinusSrcAlpha) })
            }
            4 => Some(wgpu::BlendState { color: c(B::Dst, B::Zero), alpha: c(B::DstAlpha, B::Zero) }),
            _ => None,
        };
        let outs = p.fragment.as_ref().map_or(0, |f| f.outputs.len());
        let targets: Vec<_> = k
            .colors
            .iter()
            .enumerate()
            .map(|(i, f)| {
                Some(wgpu::ColorTargetState {
                    format: *f,
                    blend,
                    write_mask: if i < outs { wgpu::ColorWrites::ALL } else { wgpu::ColorWrites::empty() },
                })
            })
            .collect();
        self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(&p.name),
            layout: Some(&self.pipeline_layout(layouts)),
            vertex: wgpu::VertexState {
                module: &vs,
                entry_point: p.vertex.as_ref().map(|v| v.entry.as_str()),
                compilation_options: Default::default(),
                buffers: &buffers,
            },
            primitive: wgpu::PrimitiveState {
                topology: [
                    wgpu::PrimitiveTopology::TriangleList,
                    wgpu::PrimitiveTopology::LineList,
                    wgpu::PrimitiveTopology::PointList,
                    wgpu::PrimitiveTopology::TriangleStrip,
                ][k.look.topology as usize],
                front_face: if k.flip { wgpu::FrontFace::Cw } else { wgpu::FrontFace::Ccw },
                cull_mode: [None, Some(wgpu::Face::Back), Some(wgpu::Face::Front)][k.look.cull as usize],
                ..Default::default()
            },
            depth_stencil: k.depth.map(|format| wgpu::DepthStencilState {
                format,
                depth_write_enabled: Some(matches!(k.look.depth, 1 | 4)),
                depth_compare: Some(
                    [
                        wgpu::CompareFunction::Always,
                        wgpu::CompareFunction::Less,
                        wgpu::CompareFunction::Less,
                        wgpu::CompareFunction::LessEqual,
                        wgpu::CompareFunction::Always,
                    ][k.look.depth as usize],
                ),
                stencil: Default::default(),
                bias: if k.colors.is_empty() {
                    wgpu::DepthBiasState { constant: 2, slope_scale: 2., clamp: 0. }
                } else {
                    Default::default()
                },
            }),
            multisample: wgpu::MultisampleState { count: k.samples, ..Default::default() },
            fragment: fs.as_ref().map(|m| wgpu::FragmentState {
                module: m,
                entry_point: p.fragment.as_ref().map(|v| v.entry.as_str()),
                compilation_options: Default::default(),
                targets: &targets,
            }),
            multiview_mask: None,
            cache: None,
        })
    }

    pub fn dispatch(&mut self, program: usize, slots: Vec<V>, n: &[f64], host: &Host) -> G<()> {
        let size = self.screen.as_ref().map_or((1, 1), |s| (s.w, s.h));
        let b = self.bind(program, &slots, size, host)?;
        let key = (program, b.filter.clone());
        if !self.compute.contains_key(&key) {
            let layouts = Rc::new(self.layouts(&self.programs[program], &b));
            let m = self.module(program, 2);
            let c = self.programs[program].compute.as_ref().unwrap();
            let pipe = self.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(&self.programs[program].name),
                layout: Some(&self.pipeline_layout(&layouts)),
                module: &m,
                entry_point: Some(&c.entry),
                compilation_options: Default::default(),
                cache: None,
            });
            self.compute.insert(key.clone(), (pipe, layouts));
        }
        let (pipe, layouts) = self.compute[&key].clone();
        let groups = self.bind_groups(&layouts, &b);
        let wg = self.programs[program].compute.as_ref().unwrap().workgroup;
        let n = std::array::from_fn(|i| (n.get(i).copied().unwrap_or(1.0) / wg[i] as f64).ceil() as u32);
        if n.iter().all(|x| *x > 0) {
            self.cmds.push(Cmd::Dispatch { pipe, groups, n })
        }
        Ok(())
    }
    /// Copy one GPU buffer or list into another.
    pub fn copy(&mut self, from: &V, to: &V) -> G<()> {
        let id = |v: &V| match v {
            V::List(l) => Some(l.id),
            v => v.downcast::<Buf>().map(|b| b.id),
        };
        let (a, b) = (id(from).ok_or("copy works on buffers")?, id(to).ok_or("copy works on buffers")?);
        let Some((ty, stride)) =
            self.lists.iter().find(|(k, _)| k.0 == a).map(|(_, l)| (Ty::Scalar { kind: l.kind, n: l.n }, l.stride))
        else {
            return Err("the source of a copy has not been used on the GPU yet".into());
        };
        let _ = b;
        let (x, ..) = self.list(from, &ty, stride, Use::Written)?;
        let (y, ..) = self.list(to, &ty, stride, Use::Written)?;
        self.cmds.push(Cmd::Copy { size: x.size().min(y.size()), from: x, to: y });
        Ok(())
    }

    // ------------------------------------------------------------ pass chains

    /// Work out, once per size, which outputs need textures and which need last frame's copy too.
    fn wire(&mut self, c: &Passes, progs: &[Vec<usize>]) -> G<()> {
        let s = self.screen.clone().ok_or("no screen")?;
        if c.state.borrow().as_ref().is_some_and(|x| x.size == (s.w, s.h)) {
            return Ok(());
        }
        let canon = crate::canonical;
        let outs: Vec<Vec<(String, Kind)>> = progs
            .iter()
            .map(|ps| {
                ps.iter()
                    .filter_map(|p| self.programs[*p].fragment.as_ref())
                    .max_by_key(|f| f.outputs.len())
                    .map_or(vec![], |f| f.outputs.iter().map(|o| (o.name.clone(), o.kind)).collect())
            })
            .collect();
        let reads: Vec<HashSet<String>> =
            progs.iter().map(|ps| ps.iter().flat_map(|p| self.programs[*p].samples().map(canon)).collect()).collect();
        let mut passes = vec![];
        for (j, o) in outs.iter().enumerate() {
            let names: Vec<String> = o.iter().map(|x| canon(&x.0)).chain([canon(&c.list[j].label)]).collect();
            // a later pass that rewrites the same output satisfies readers after it
            let reader = |i: usize| {
                names
                    .iter()
                    .any(|n| reads[i].contains(n) && !(j + 1..i).any(|k| outs[k].iter().any(|x| canon(&x.0) == *n)))
            };
            let later = (j + 1..progs.len()).any(reader);
            let history = (0..=j).any(|i| reads[i].iter().any(|n| names.contains(n)));
            let (w, h) = c.list[j].size.unwrap_or((s.w, s.h));
            let formats: Vec<F> = o
                .iter()
                .map(|x| match x.1 {
                    Kind::F32 => F::Rgba32Float,
                    Kind::U32 => F::Rgba32Uint,
                    Kind::I32 => F::Rgba32Sint,
                })
                .collect();
            let targets = if later || history {
                (0..1 + history as usize)
                    .map(|_| self.make_target(w, h, &formats, c.list[j].depth, 1, true, [0.0; 4]))
                    .collect()
            } else {
                vec![]
            };
            passes.push(Wired { outputs: o.iter().map(|x| x.0.clone()).collect(), targets });
        }
        *c.state.borrow_mut() = Some(PassState { size: (s.w, s.h), passes, flip: false });
        Ok(())
    }
    /// Begin pass `i`: returns the target to draw into (`None` = the screen) after exposing earlier results as samplers.
    pub fn enter_pass(&mut self, c: &Passes, progs: &[Vec<usize>], i: usize) -> G<Option<Rc<Target>>> {
        self.wire(c, progs)?;
        let st = c.state.borrow();
        let st = st.as_ref().unwrap();
        self.wired.clear();
        let now = st.flip as usize;
        for (j, p) in st.passes.iter().enumerate() {
            // passes before this one were drawn this frame; the rest still hold the previous frame
            let t = if j < i {
                p.targets.get(now.min(p.targets.len().saturating_sub(1)))
            } else if p.targets.len() == 2 {
                p.targets.get(1 - now)
            } else {
                None
            };
            let Some(t) = t else { continue };
            let mut add = |n: &str, x: &Rc<Tex>| {
                self.wired.retain(|w| crate::canonical(&w.0) != crate::canonical(n));
                self.wired.push((n.into(), x.clone()))
            };
            for (n, x) in p.outputs.iter().zip(&t.colors) {
                add(n, x)
            }
            if let Some(x) = t.colors.first().or(t.depth.as_ref()) {
                add(&c.list[j].label, x)
            }
        }
        let p = &st.passes[i];
        Ok(p.targets.get(now.min(p.targets.len().saturating_sub(1))).cloned())
    }
    pub fn is_wired(&self, n: &str) -> bool {
        let c = crate::canonical(n);
        self.wired.iter().any(|w| crate::canonical(&w.0) == c)
    }
    pub fn leave_passes(&mut self, c: &Passes) {
        self.wired.clear();
        if let Some(s) = &mut *c.state.borrow_mut() {
            s.flip = !s.flip
        }
    }
    pub fn draw_pass(&mut self, d: Draw, to: Option<Rc<Target>>, host: &Host) -> G<()> {
        let to = match to {
            Some(t) => t,
            None => self.target(None, host)?,
        };
        self.draw_to(d, to, host)
    }

    // ------------------------------------------------------------ frame

    /// Encode everything recorded since the last call and show the screen on `view`.
    pub fn finish(&mut self, show: Option<(&wgpu::TextureView, F)>, host: &Host) {
        if let (Some(s), false) = (self.screen.clone(), show.is_none()) {
            if !self.cleared.contains(&s.id) && !self.cmds.is_empty() {
                self.start(&s, None, host)
            }
        }
        if self.arena.len() as u64 > self.arena_buf.size() {
            // too small: the recorded bind groups point at the old buffer, so draw this frame's overflow next time around
            let size = (self.arena.len() as u64 * 2).next_power_of_two();
            self.arena_buf = Self::arena(&self.device, size);
            self.arena_id = fresh_id();
            self.groups.clear();
            self.cmds.clear();
            self.arena.clear();
            self.cleared.clear();
            return;
        }
        if !self.arena.is_empty() {
            self.arena.resize(self.arena.len().next_multiple_of(4), 0);
            self.queue.write_buffer(&self.arena_buf, 0, &self.arena)
        }
        let mut enc = self.device.create_command_encoder(&Default::default());
        let cmds = std::mem::take(&mut self.cmds);
        let mut i = 0;
        while i < cmds.len() {
            match &cmds[i] {
                Cmd::Zero(b) => {
                    enc.clear_buffer(b, 0, None);
                    i += 1
                }
                Cmd::Copy { from, to, size } => {
                    enc.copy_buffer_to_buffer(from, 0, to, 0, *size);
                    i += 1
                }
                Cmd::Dispatch { .. } => {
                    let mut p = enc.begin_compute_pass(&Default::default());
                    while let Some(Cmd::Dispatch { pipe, groups, n }) = cmds.get(i) {
                        p.set_pipeline(pipe);
                        for (g, b, o) in groups {
                            p.set_bind_group(*g, b, o)
                        }
                        p.dispatch_workgroups(n[0], n[1], n[2]);
                        i += 1;
                    }
                }
                Cmd::Clear(t) | Cmd::Draw { to: t, .. } => {
                    let clear = if let Cmd::Clear(t) = &cmds[i] {
                        i += 1;
                        Some(t.clear)
                    } else {
                        None
                    };
                    let ops = |v| wgpu::Operations {
                        load: clear.map_or(wgpu::LoadOp::Load, |_| wgpu::LoadOp::Clear(v)),
                        store: wgpu::StoreOp::Store,
                    };
                    let c = clear.unwrap_or([0.0; 4]).map(|x| x as f64);
                    let colors: Vec<_> = t
                        .colors
                        .iter()
                        .enumerate()
                        .map(|(k, x)| {
                            Some(wgpu::RenderPassColorAttachment {
                                view: t.msaa.get(k).unwrap_or(&x.view),
                                depth_slice: None,
                                resolve_target: t.msaa.get(k).map(|_| &x.view),
                                ops: ops(wgpu::Color { r: c[0], g: c[1], b: c[2], a: c[3] }),
                            })
                        })
                        .collect();
                    let depth = t.depth.as_ref().map(|d| wgpu::RenderPassDepthStencilAttachment {
                        view: &d.view,
                        depth_ops: Some(wgpu::Operations {
                            load: clear.map_or(wgpu::LoadOp::Load, |_| wgpu::LoadOp::Clear(1.0)),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    });
                    let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: None,
                        color_attachments: &colors,
                        depth_stencil_attachment: depth,
                        ..Default::default()
                    });
                    let id = t.id;
                    while let Some(Cmd::Draw { to, pipe, groups, vertex, index, count, instances, viewport }) =
                        cmds.get(i)
                    {
                        if to.id != id {
                            break;
                        }
                        p.set_pipeline(pipe);
                        for (g, b, o) in groups {
                            p.set_bind_group(*g, b, o)
                        }
                        for (k, v) in vertex.iter().enumerate() {
                            p.set_vertex_buffer(k as u32, v.slice(..))
                        }
                        let v = viewport.unwrap_or([0.0, 0.0, to.w as f32, to.h as f32]);
                        p.set_viewport(v[0], v[1], v[2], v[3], 0.0, 1.0);
                        match index {
                            Some(b) => {
                                p.set_index_buffer(b.slice(..), wgpu::IndexFormat::Uint32);
                                p.draw_indexed(0..*count, 0, 0..*instances)
                            }
                            None => p.draw(0..*count, 0..*instances),
                        }
                        i += 1;
                    }
                }
            }
        }
        if let (Some((view, format)), Some(s)) = (show, self.screen.clone()) {
            self.present(&mut enc, view, format, &s)
        }
        self.queue.submit([enc.finish()]);
        for r in self.reads.iter().filter(|r| r.state.get() == 0) {
            r.state.set(1);
            let done = Ready(r.state.clone());
            r.staging.slice(..).map_async(wgpu::MapMode::Read, move |ok| {
                let d = done;
                if ok.is_ok() {
                    d.0.set(2)
                }
            });
        }
        self.arena.clear();
        self.cleared.clear();
        self.frame += 1;
        let f = self.frame;
        self.groups.retain(|_, g| f - g.1 < 120);
        for id in take_dropped() {
            self.lists.retain(|k, _| k.0 != id);
            self.textures.retain(|k, _| k.0 != id)
        }
    }
    fn present(&mut self, enc: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, format: F, s: &Target) {
        let (d, gl) = (&self.device, self.gl);
        let pipe = self.blit.entry((format, gl)).or_insert_with(|| {
            let src = format!("@group(0) @binding(0) var t: texture_2d<f32>;
                @vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {{ return vec4f(f32(i & 1) * 4. - 1., f32(i >> 1) * 4. - 1., 0., 1.); }}
                @fragment fn fs(@builtin(position) p: vec4f) -> @location(0) vec4f {{ let q = vec2i(p.xy); return textureLoad(t, vec2i(q.x, {}), 0); }}", if gl { "i32(textureDimensions(t).y) - 1 - q.y" } else { "q.y" });
            let m = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("present"), source: wgpu::ShaderSource::Wgsl(src.into()) });
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor { label: Some("present"), layout: None, vertex: wgpu::VertexState { module: &m, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] }, primitive: Default::default(), depth_stencil: None, multisample: Default::default(),
                fragment: Some(wgpu::FragmentState { module: &m, entry_point: Some("fs"), compilation_options: Default::default(), targets: &[Some(format.into())] }), multiview_mask: None, cache: None })
        }).clone();
        let g = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipe.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&s.colors[0].view),
            }],
        });
        let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("present"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        p.set_pipeline(&pipe);
        p.set_bind_group(0, &g, &[]);
        p.draw(0..3, 0..1);
    }
    /// Copy a buffer back to the CPU; `arrived` hands it over a frame or so later.
    pub fn read(&mut self, v: &V, then: V) -> G<()> {
        let Some((buf, stride, n, kind, count)) = self.buffer_of(v) else {
            return Err("`read` was given something that is not on the GPU yet".into());
        };
        let size = (count * stride as usize) as u64;
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("read"),
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.cmds.push(Cmd::Copy { from: buf, to: staging.clone(), size });
        self.reads.push(Read { staging, stride, n, kind, then, state: Rc::new(Cell::new(0)) });
        Ok(())
    }
    pub fn arrived(&mut self) -> Vec<(V, V)> {
        let mut out = vec![];
        self.reads.retain(|r| {
            if r.state.get() < 2 {
                return true;
            }
            let Ok(d) = r.staging.slice(..).get_mapped_range() else { return false };
            let (s, n) = (r.stride as usize, r.n.max(1) as usize);
            let num = |b: &[u8]| {
                let b = [b[0], b[1], b[2], b[3]];
                match r.kind {
                    Kind::F32 => f32::from_le_bytes(b) as f64,
                    Kind::I32 => i32::from_le_bytes(b) as f64,
                    Kind::U32 => u32::from_le_bytes(b) as f64,
                }
            };
            let v = if n == 1 {
                V::nums(d.chunks_exact(s).map(num).collect())
            } else {
                V::vecs(
                    n as u8,
                    d.chunks_exact(s)
                        .flat_map(|c| (0..n).map(|k| num(&c[k * 4..]) as f32).collect::<Vec<_>>())
                        .collect(),
                )
            };
            out.push((r.then.clone(), v));
            false
        });
        out
    }
    /// The buffer behind a list or `buffer(n)`, with its element layout, for reading back.
    pub fn buffer_of(&self, v: &V) -> Option<(wgpu::Buffer, u32, u8, Kind, usize)> {
        let id = match v {
            V::List(l) => l.id,
            v => v.downcast::<Buf>()?.id,
        };
        self.lists
            .iter()
            .filter(|(k, _)| k.0 == id)
            .max_by_key(|(_, b)| b.gpu_owned)
            .map(|(_, b)| (b.buf.clone(), b.stride, b.n, b.kind, b.count))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Use {
    Vertex,
    Read,
    Written,
}
enum Bind {
    Uniform(u32),
    Storage(wgpu::Buffer, bool),
    Texture(Rc<Tex>, wgpu::TextureViewDimension, TexKind, bool, bool),
    Image(Rc<Tex>, F, wgpu::TextureViewDimension, wgpu::StorageTextureAccess),
    Sampler(wgpu::Sampler, bool, bool),
}
struct Bound {
    res: Vec<(u32, u32, Bind, u64)>,
    filter: Vec<bool>,
    base: Vec<usize>,
    blocks: Vec<Block>,
}

// ---------------------------------------------------------------- laying values out in memory

pub fn size_of(t: &Ty) -> u32 {
    match t {
        Ty::Scalar { n, .. } => *n as u32 * 4,
        Ty::Mat { cols, rows } => *cols as u32 * if *rows == 2 { 8 } else { 16 },
        Ty::Array { len, stride, .. } => len.unwrap_or(1) * stride,
        Ty::Struct { size, .. } => *size,
    }
}

fn put(kind: Kind, x: f64, out: &mut [u8]) {
    out[..4].copy_from_slice(&match kind {
        Kind::F32 => (x as f32).to_le_bytes(),
        Kind::I32 => (x as i32).to_le_bytes(),
        Kind::U32 => (x as i64 as u32).to_le_bytes(),
    })
}

/// Write one script value as a GPU type.
pub fn write(t: &Ty, v: &V, out: &mut [u8]) -> G<()> {
    let bad = || Err(format!("expected {}, got {}", show(t), v.kind()));
    match (t, v) {
        (Ty::Scalar { kind, n: 1 }, v) => match v.num() {
            Some(x) => put(*kind, x, out),
            None => return bad(),
        },
        (Ty::Scalar { kind, n }, V::Vec(m, c)) if m >= n || (*m == 3 && *n == 4) => {
            for i in 0..*n as usize {
                put(*kind, if i < *m as usize { c[i] as f64 } else { 1.0 }, &mut out[i * 4..])
            }
        }
        (Ty::Scalar { kind, n: 4 }, V::Quat(c)) => {
            for i in 0..4 {
                put(*kind, c[i] as f64, &mut out[i * 4..])
            }
        }
        (Ty::Mat { cols, rows }, V::Mat(m)) => {
            let (d, n): (&[f32], usize) = match &**m {
                Mat::M3(m) => (m, 3),
                Mat::M4(m) => (m, 4),
            };
            if n < *cols as usize || n < *rows as usize {
                return bad();
            }
            let stride = if *rows == 2 { 2 } else { 4 };
            for c in 0..*cols as usize {
                for r in 0..*rows as usize {
                    put(Kind::F32, d[c * n + r] as f64, &mut out[(c * stride + r) * 4..])
                }
            }
        }
        (Ty::Array { of, len, stride }, V::List(l)) => {
            let d = l.data.borrow();
            let cap = len.unwrap_or(u32::MAX).min(out.len() as u32 / stride) as usize;
            // flat numbers fill vector elements component by component
            if let (Items::Nums(v), Ty::Scalar { kind, n }) = (&*d, &**of) {
                if *n > 1 {
                    for (i, x) in v.iter().enumerate().take(cap * *n as usize) {
                        put(*kind, *x, &mut out[i / *n as usize * *stride as usize + i % *n as usize * 4..])
                    }
                    return Ok(());
                }
            }
            for i in 0..d.len().min(cap) {
                write(of, &d.get(i), &mut out[i * *stride as usize..])?
            }
        }
        (Ty::Array { of, .. }, v) => write(of, v, out)?,
        (Ty::Struct { fields, .. }, V::Map(_) | V::Obj(_)) => {
            for (n, o, t) in fields {
                if n.starts_with('_') {
                    continue;
                }
                let f = field(v, n).ok_or_else(|| format!("no field `{n}`"))?;
                write(t, &f, &mut out[*o as usize..]).map_err(|e| format!(".{n}: {e}"))?;
            }
        }
        _ => return bad(),
    }
    Ok(())
}
/// A field of a map or object, matched loosely.
pub fn field(v: &V, n: &str) -> Option<V> {
    let c = crate::canonical(n);
    match v {
        V::Map(m) => m.get_str(n).or_else(|| {
            m.keys
                .borrow()
                .iter()
                .position(|k| matches!(k, V::Str(s) if crate::canonical(s) == c))
                .map(|i| m.vals.borrow()[i].clone())
        }),
        V::Obj(o) => o
            .class
            .fields
            .iter()
            .position(|f| **f == *n)
            .or_else(|| o.class.fields.iter().position(|f| crate::canonical(f) == c))
            .map(|i| o.fields.borrow()[i].clone()),
        _ => None,
    }
}
fn show(t: &Ty) -> String {
    match t {
        Ty::Scalar { n: 1, .. } => "a number".into(),
        Ty::Scalar { n, .. } => format!("a vec{n}"),
        Ty::Mat { cols, .. } => format!("a mat{cols}"),
        Ty::Array { of, .. } => format!("a list of {}", show(of)),
        Ty::Struct { .. } => "a map or object".into(),
    }
}

/// Pack a list into an array of GPU elements; returns the bytes and the element count.
fn pack(d: &Items, ty: &Ty, stride: u32) -> G<(Vec<u8>, usize)> {
    let s = stride as usize;
    if let Ty::Scalar { kind, n } = ty {
        let n = *n as usize;
        match d {
            Items::Vecs(m, v) if *kind == Kind::F32 && *m as usize == n && s == n * 4 => {
                return Ok((bytemuck::cast_slice(v).to_vec(), v.len() / n))
            }
            Items::Vecs(m, v) => {
                let m = *m as usize;
                if n == 1 {
                    let mut b = vec![0; v.len() * s];
                    for (i, x) in v.iter().enumerate() {
                        put(*kind, *x as f64, &mut b[i * s..])
                    }
                    return Ok((b, v.len()));
                }
                let c = v.len() / m;
                let mut b = vec![0; c * s];
                for i in 0..c {
                    for k in 0..m.min(n) {
                        put(*kind, v[i * m + k] as f64, &mut b[i * s + k * 4..])
                    }
                }
                return Ok((b, c));
            }
            Items::Nums(v) => {
                let c = v.len().div_ceil(n);
                let mut b = vec![0; c * s];
                for (i, x) in v.iter().enumerate() {
                    put(*kind, *x, &mut b[i / n * s + i % n * 4..])
                }
                return Ok((b, c));
            }
            Items::Any(_) => {}
        }
    }
    let mut b = vec![0; d.len() * s];
    for (i, v) in d.iter().enumerate() {
        write(ty, &v, &mut b[i * s..]).map_err(|e| format!("item {i}: {e}"))?
    }
    Ok((b, d.len()))
}
thread_local!(static DROPPED: Cell<Vec<u64>> = const { Cell::new(vec![]) });
pub fn dropped(id: u64) {
    let _ = DROPPED.try_with(|d| {
        let mut v = d.take();
        v.push(id);
        d.set(v)
    });
}
fn take_dropped() -> Vec<u64> {
    DROPPED.with(|d| d.take())
}

impl Gpu {
    pub(crate) fn clear_ints(&mut self, v: &V) -> G<()> {
        let (buf, ..) = self.list(v, &Ty::Scalar { kind: Kind::I32, n: 1 }, 4, Use::Written)?;
        self.cmds.push(Cmd::Zero(buf));
        Ok(())
    }
    pub(crate) fn snapshot(&mut self, v: &V, to: &V, t: crate::kernel::T) -> G<()> {
        use crate::kernel::{El, T};
        let ty = match t {
            T::L(El::Vec(n, _)) => Ty::Scalar { kind: Kind::F32, n },
            T::L(El::Mat(n)) => Ty::Mat { cols: n, rows: n },
            _ => Ty::Scalar { kind: Kind::F32, n: 1 },
        };
        let stride = match size_of(&ty) {
            12 => 16,
            n => n,
        };
        let (from, ..) = self.list(v, &ty, stride, Use::Read)?;
        let (to, ..) = self.list(to, &ty, stride, Use::Written)?;
        self.cmds.push(Cmd::Copy { size: from.size().min(to.size()), from, to });
        Ok(())
    }
}
