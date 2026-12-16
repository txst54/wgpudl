//! Shader front-end: GLSL ES 1.00/3.00, desktop GLSL or WGSL in; validated WGSL plus a reflection table out.
//!
//! WebGL-era GLSL needs three things WebGPU lacks: loose uniforms (packed into one uniform block per
//! stage), combined samplers (split into texture + sampler) and GL clip space (patched in `main`).
use std::collections::{HashMap, HashSet};
mod channels;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Stage {
    Vertex,
    Fragment,
    Compute,
}

/// A member of a uniform block, as laid out by naga.
#[derive(Clone, Debug)]
pub struct Field {
    pub name: String,
    pub offset: u32,
    pub ty: Ty,
}

/// CPU-visible shape of a host-shareable type.
#[derive(Clone, Debug, PartialEq)]
pub enum Ty {
    Scalar { kind: Kind, n: u8 },
    Mat { cols: u8, rows: u8 },
    Array { of: Box<Ty>, len: Option<u32>, stride: u32 },
    Struct { fields: Vec<(String, u32, Ty)>, size: u32 },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    F32,
    I32,
    U32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Res {
    Uniform { ty: Ty, size: u32 },
    Storage { ty: Ty, writable: bool },
    Texture { dim: wgpu::TextureViewDimension, kind: TexKind, multisampled: bool },
    StorageTexture { dim: wgpu::TextureViewDimension, format: wgpu::TextureFormat, access: wgpu::StorageTextureAccess },
    Sampler { comparison: bool },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TexKind {
    Float,
    Sint,
    Uint,
    Depth,
}

#[derive(Clone, Debug)]
pub struct Binding {
    pub group: u32,
    pub slot: u32,
    pub name: String,
    pub res: Res,
    pub stages: wgpu::ShaderStages,
}

#[derive(Clone, Debug)]
pub struct Attr {
    pub name: String,
    pub location: u32,
    pub kind: Kind,
    pub n: u8,
}

/// One compiled stage.
#[derive(Clone, Debug)]
pub struct Module {
    pub wgsl: String,
    pub entry: String,
    pub bindings: Vec<Binding>,
    pub inputs: Vec<Attr>,
    pub outputs: Vec<Attr>,
    pub workgroup: [u32; 3],
    /// True when the source was GLSL, so clip space and texture rows follow GL conventions.
    pub gl: bool,
}

// ---------------------------------------------------------------- source handling

pub fn strip_comments(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), Vec::with_capacity(s.len()), 0);
    while i < b.len() {
        if b[i..].starts_with(b"//") {
            while i < b.len() && b[i] != b'\n' {
                i += 1
            }
        } else if b[i..].starts_with(b"/*") {
            i += 2;
            while i < b.len() && !b[i..].starts_with(b"*/") {
                if b[i] == b'\n' {
                    out.push(b'\n')
                }
                i += 1
            }
            i = (i + 2).min(b.len());
            out.push(b' ');
        } else {
            out.push(b[i]);
            i += 1
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Names mentioned by `#include "x"` lines.
pub fn includes(src: &str) -> Vec<String> {
    src.lines()
        .filter_map(|l| l.trim().strip_prefix("#include"))
        .map(|r| r.trim().trim_matches(['"', '<', '>']).to_string())
        .collect()
}

/// Resolve beside the containing shader first. Older apps also share a
/// shaders/ directory and sometimes keep includes beside the entry script.
pub fn candidates(parent: &str, name: &str) -> Vec<String> {
    let mut result = vec![];
    for base in [parent, "shaders/_", "_"] {
        if let Ok(p) = crate::lang::modules::relative(base, name) {
            if !result.contains(&p) {
                result.push(p)
            }
        }
    }
    result
}

/// Splice each dependency at most once per stage, using the resolved path
/// as its identity so independent modules can each include e.g. math.glsl.
pub fn expand_at(
    parent: &str,
    src: &str,
    files: &dyn Fn(&str) -> Option<String>,
    seen: &mut HashSet<String>,
) -> Result<String, String> {
    let mut out = String::new();
    for l in src.lines() {
        if let Some(r) = l.trim().strip_prefix("#include") {
            let name = r.trim().trim_matches(['"', '<', '>']);
            let (path, body) = candidates(parent, name)
                .into_iter()
                .find_map(|p| files(&p).map(|s| (p, s)))
                .ok_or_else(|| format!("shader include \"{name}\" not found in \"{parent}\""))?;
            if seen.insert(path.clone()) {
                out += &expand_at(&path, &body, files, seen)?;
            }
        } else {
            out += l;
            out.push('\n')
        }
    }
    Ok(out)
}
pub fn expand(src: &str, files: &dyn Fn(&str) -> Option<String>, seen: &mut HashSet<String>) -> Result<String, String> {
    expand_at("", src, files, seen)
}

/// Split a combined file on `#vertex` / `#fragment` lines; text above the first marker is shared.
pub fn split_stages(src: &str) -> (Option<String>, Option<String>) {
    let (mut common, mut v, mut f, mut cur) = (String::new(), None::<String>, None::<String>, 0);
    for l in src.lines() {
        match l.trim() {
            "#vertex" => {
                cur = 1;
                v = Some(common.clone())
            }
            "#fragment" => {
                cur = 2;
                f = Some(common.clone())
            }
            _ => {
                let t = match cur {
                    0 => &mut common,
                    1 => v.as_mut().unwrap(),
                    _ => f.as_mut().unwrap(),
                };
                *t += l;
                t.push('\n');
            }
        }
    }
    (v, f)
}

/// Select a no-argument GLSL fragment function as this pass's entry. Keep the shared vertex stage.
pub fn select_fragment(fragment: &mut Option<String>, entry: &str) -> Result<(), String> {
    if !channels::ident(entry) {
        return Err(format!("invalid GLSL fragment entry `{entry}`"));
    }
    let src = fragment.as_mut().ok_or_else(|| format!("missing #fragment for `{entry}`"))?;
    if entry != "main" {
        src.push_str(&format!("\nvoid main() {{ {entry}(); }}\n"));
    }
    Ok(())
}

// ---------------------------------------------------------------- GLSL ES -> naga's GLSL

fn tokens(s: &str) -> Vec<&str> {
    let (b, mut v, mut i) = (s.as_bytes(), vec![], 0);
    while i < b.len() {
        let st = i;
        let c = b[i];
        if c.is_ascii_alphabetic() || c == b'_' {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1
            }
        } else if c.is_ascii_digit() || (c == b'.' && i + 1 < b.len() && b[i + 1].is_ascii_digit()) {
            while i < b.len()
                && (b[i].is_ascii_alphanumeric()
                    || b[i] == b'.'
                    || ((b[i] == b'-' || b[i] == b'+') && matches!(b[i - 1], b'e' | b'E')))
            {
                i += 1
            }
        } else if c.is_ascii_whitespace() && c != b'\n' {
            while i < b.len() && b[i].is_ascii_whitespace() && b[i] != b'\n' {
                i += 1
            }
        } else {
            i += 1;
            while i < b.len() && !s.is_char_boundary(i) {
                i += 1
            }
        }
        v.push(&s[st..i]);
    }
    v
}

#[derive(Clone, Debug)]
struct Decl {
    storage: &'static str,
    ty: String,
    name: String,
    array: String,
}

const SAMPLERS: [(&str, &str); 4] = [
    ("sampler2D", "texture2D"),
    ("usampler2D", "utexture2D"),
    ("isampler2D", "itexture2D"),
    ("sampler3D", "texture3D"),
];

/// Pull `uniform` / `attribute` / `varying` / `in` / `out` declarations out of global scope.
fn split_decls(src: &str, vertex: bool) -> (String, Vec<Decl>) {
    let (mut body, mut decls, mut depth) = (String::new(), vec![], 0i32);
    let t = tokens(src);
    let mut i = 0;
    let mut start = true; // at a statement boundary
    while i < t.len() {
        let w = t[i];
        if w == "#" && start {
            // preprocessor line
            while i < t.len() && t[i] != "\n" {
                body += t[i];
                i += 1
            }
            continue;
        }
        if depth == 0
            && start
            && matches!(
                w,
                "uniform" | "attribute" | "varying" | "in" | "out" | "layout" | "precision" | "flat" | "smooth"
            )
        {
            let mut stmt = vec![];
            while i < t.len() && t[i] != ";" {
                if !t[i].trim().is_empty() {
                    stmt.push(t[i])
                }
                i += 1
            }
            i += 1;
            if stmt[0] == "precision" {
                continue;
            }
            if stmt[0] == "layout" {
                let e = stmt.iter().position(|x| *x == ")").unwrap_or(0);
                stmt.drain(..=e);
            }
            let flat = stmt[0] == "flat";
            stmt.retain(|x| !matches!(*x, "flat" | "smooth" | "highp" | "mediump" | "lowp"));
            let storage = match (stmt[0], vertex) {
                ("uniform", _) => "uniform",
                ("attribute", _) | ("in", true) => "attr",
                ("in", false) => "vin",
                ("varying", true) | ("out", true) => "vout",
                ("varying", false) => "vin",
                _ => "out",
            };
            let storage = match storage {
                "vin" if flat => "fin",
                "vout" if flat => "fout",
                s => s,
            };
            let ty = stmt[1].to_string();
            for part in stmt[2..].split(|x| *x == ",") {
                if part.is_empty() {
                    continue;
                }
                let init = part.iter().position(|x| *x == "=").unwrap_or(part.len());
                decls.push(Decl { storage, ty: ty.clone(), name: part[0].into(), array: part[1..init].concat() });
            }
            start = true;
            continue;
        }
        match w {
            "{" | "(" => depth += 1,
            "}" | ")" => depth -= 1,
            _ => {}
        }
        if !w.trim().is_empty() {
            start = matches!(w, ";" | "}") || (w == "\n" && start)
        }
        if w == "\n" && depth == 0 && body.trim_end().is_empty() {
            start = true
        }
        body += w;
        i += 1;
    }
    (body, decls)
}

/// Inline `const int N = 64;` so N can size an array inside a function (naga only folds globals).
fn fold_consts(src: &str) -> String {
    let t = tokens(src);
    let (mut vals, mut out, mut i) = (HashMap::new(), String::new(), 0);
    while i < t.len() {
        if t[i] == "const" {
            let mut j = i;
            let mut stmt = vec![];
            while j < t.len() && t[j] != ";" {
                if !t[j].trim().is_empty() {
                    stmt.push(t[j])
                }
                j += 1
            }
            if stmt.len() == 5 && stmt[1] == "int" && stmt[4].parse::<i64>().is_ok() {
                vals.insert(stmt[2], stmt[4]);
                i = j + 1;
                continue;
            }
        }
        out += vals.get(t[i]).copied().unwrap_or(t[i]);
        i += 1;
    }
    out
}

/// `float a, b;` inside a function -> `float a = float(0), b = float(0);`. WebGL zeroes locals every time the
/// declaration runs; naga lifts them out of loops, where they would keep the last turn's value.
fn zero_locals(body: &str) -> String {
    const TYPES: [&str; 16] = [
        "float", "int", "uint", "bool", "vec2", "vec3", "vec4", "ivec2", "ivec3", "ivec4", "uvec2", "uvec3", "uvec4",
        "bvec2", "bvec3", "bvec4",
    ];
    let t = tokens(body);
    let (mut out, mut i, mut depth, mut paren, mut start) = (String::new(), 0, 0, 0, true);
    while i < t.len() {
        if t[i] == "struct" {
            while i < t.len() && t[i] != "}" {
                out += t[i];
                i += 1
            }
            out += "}";
            i += 1;
            continue;
        }
        if depth > 0 && paren == 0 && start && TYPES.contains(&t[i]) {
            let end = (i..t.len()).find(|j| t[*j] == ";").unwrap_or(t.len());
            let stmt: Vec<&str> = t[i..end].iter().copied().filter(|w| !w.trim().is_empty()).collect();
            if stmt[1..].iter().enumerate().all(|(k, w)| {
                if k % 2 == 0 {
                    w.starts_with(|c: char| c.is_alphabetic() || c == '_')
                } else {
                    *w == ","
                }
            }) && stmt.len() > 1
            {
                let zero = if t[i].starts_with('b') { "false" } else { "0" };
                for n in stmt[1..].iter().step_by(2) {
                    out += &format!("{0} {n} = {0}({zero});", t[i])
                }
                i = end + 1;
                continue;
            }
        }
        match t[i] {
            "{" => depth += 1,
            "}" => depth -= 1,
            "(" => paren += 1,
            ")" => paren -= 1,
            _ => {}
        }
        if !t[i].trim().is_empty() {
            start = matches!(t[i], ";" | "{" | "}")
        }
        out += t[i];
        i += 1;
    }
    out
}

/// Drop functions `main` never reaches, so what only they use need not be supplied.
fn reachable(body: &str) -> String {
    let t = tokens(body);
    let solid = |i: usize| !t[i].trim().is_empty();
    let (mut spans, mut i, mut start) = (vec![], 0, 0); // (first token, end, name)
    while i < t.len() {
        match t[i] {
            "#" => {
                while i < t.len() && t[i] != "\n" {
                    i += 1
                }
                start = i;
                continue;
            }
            "{" => {
                // `type name(args) {` at the top level opens a function
                let head: Vec<usize> = (start..i).filter(|j| solid(*j)).collect();
                let open = head.iter().position(|j| t[*j] == "(");
                let mut d = 1;
                let mut j = i + 1;
                while j < t.len() && d > 0 {
                    match t[j] {
                        "{" => d += 1,
                        "}" => d -= 1,
                        _ => {}
                    }
                    j += 1
                }
                if let (Some(o), Some(&")")) = (open, head.last().map(|j| &t[*j])) {
                    if o == 2 {
                        spans.push((start, j, t[head[1]]));
                        i = j;
                        start = j;
                        continue;
                    }
                }
                i = j;
                continue;
            }
            ";" => start = i + 1,
            _ => {}
        }
        i += 1;
    }
    let mut live: HashSet<&str> = HashSet::from(["main"]);
    let inside = |i: usize| spans.iter().position(|s| s.0 <= i && i < s.1);
    for (i, w) in t.iter().enumerate() {
        if inside(i).is_none() {
            live.insert(w);
        }
    }
    loop {
        let n = live.len();
        for s in &spans {
            if live.contains(s.2) {
                live.extend(t[s.0..s.1].iter())
            }
        }
        if live.len() == n {
            break;
        }
    }
    let (mut out, mut i) = (String::new(), 0);
    while i < t.len() {
        if let Some(s) = spans.iter().find(|s| s.0 == i && !live.contains(s.2)) {
            i = s.1;
            continue;
        }
        out += t[i];
        i += 1;
    }
    out
}

/// Rewrite one GLSL stage into the dialect naga understands. `varyings` carries names -> locations from vertex to fragment.
pub fn modernise(src: &str, stage: Stage, varyings: &mut HashMap<String, u32>) -> String {
    let src = strip_comments(src).replace("\r\n", "\n").replace('\r', "\n");
    let src: String = src
        .lines()
        .filter(|l| !l.trim().starts_with("#version") && !l.trim().starts_with("#extension"))
        .map(|l| format!("{l}\n"))
        .collect();
    let src = fold_consts(&src);
    let vertex = stage == Stage::Vertex;
    let (body, mut decls) = split_decls(&src, vertex);
    let body = zero_locals(&reachable(&body));
    let toks = tokens(&body);
    let used: HashSet<&str> = toks.iter().copied().collect();
    decls.retain(|d| {
        used.contains(d.name.as_str())
            || !matches!(d.storage, "uniform" | "attr") && !d.name.starts_with("out_wdl_channel_")
    });
    let mut seen = HashSet::new();
    decls.retain(|d| seen.insert(d.name.clone()));
    if used.contains("gl_FragColor") {
        decls.push(Decl { storage: "out", ty: "vec4".into(), name: "wdl_FragColor".into(), array: String::new() })
    }

    let mut head = String::from("#version 440 core\n");
    let (base, mut slot) = if vertex { (0, 10) } else { (1, 40) };
    let block: Vec<&Decl> =
        decls.iter().filter(|d| d.storage == "uniform" && !SAMPLERS.iter().any(|s| s.0 == d.ty)).collect();
    if !block.is_empty() {
        head += &format!("layout(std140, set=0, binding={base}) uniform WdlUniforms{base} {{\n");
        for d in block {
            head += &format!("  {} {}{};\n", d.ty, d.name, d.array)
        }
        head += "};\n";
    }
    let (mut attr, mut out) = (0, 0);
    for d in &decls {
        let (ty, name) = (&d.ty, &d.name);
        match d.storage {
            "uniform" => {
                if let Some(s) = SAMPLERS.iter().find(|s| s.0 == d.ty) {
                    head += &format!("layout(set=0, binding={slot}) uniform {} {name};\n", s.1);
                    head += &format!("layout(set=0, binding={}) uniform sampler {name}_smp;\n", slot + 1);
                    slot += 2;
                }
            }
            "attr" => {
                head += &format!("layout(location={attr}) in {ty} {name};\n");
                attr += if ty == "mat4" { 4 } else { 1 }
            }
            "vout" | "fout" => {
                let n = varyings.len() as u32;
                let l = *varyings.entry(name.clone()).or_insert(n);
                head += &format!(
                    "layout(location={l}) {}out {ty} {name};\n",
                    if d.storage == "fout" { "flat " } else { "" }
                );
            }
            "vin" | "fin" => {
                if let Some(l) = varyings.get(name) {
                    head += &format!(
                        "layout(location={l}) {}in {ty} {name};\n",
                        if d.storage == "fin" { "flat " } else { "" }
                    );
                } else {
                    head += &format!("{ty} {name};\n")
                }
            }
            _ => {
                head += &format!("layout(location={out}) out {ty} {name};\n");
                out += 1
            }
        }
    }
    if used.contains("texture") || used.contains("texture2D") || used.contains("texelFetch") {
        head += &format!("layout(set=0, binding={}) uniform sampler wdl_smp;\n", base + 2)
    }

    let globals: HashSet<&str> = decls.iter().filter(|d| d.storage == "uniform").map(|d| d.name.as_str()).collect();
    let mut b = String::new();
    let mut i = 0;
    let next = |mut j: usize| {
        j += 1;
        while j < toks.len() && toks[j].trim().is_empty() {
            j += 1
        }
        j
    };
    while i < toks.len() {
        let w = toks[i];
        let n = next(i);
        match w {
            "gl_FragColor" => b += "wdl_FragColor",
            "highp" | "mediump" | "lowp" => {}
            "main" if vertex => b += "wdl_main",
            "4294967295" => b += "4294967295u",
            "texture" | "texture2D" | "texelFetch" if toks.get(n) == Some(&"(") => {
                // f(tex, args) -> f(sampler2D(tex, smp), args); explicit LOD keeps WGSL happy in non-uniform control flow
                let a = next(n);
                let tex = toks[a];
                let smp = if globals.contains(tex) { format!("{tex}_smp") } else { "wdl_smp".into() };
                if w == "texelFetch" {
                    b += &format!("texelFetch({tex}");
                    i = a + 1;
                    continue;
                }
                b += &format!("textureLod(sampler2D({tex}, {smp})");
                let (mut d, mut j) = (1, a + 1);
                while j < toks.len() {
                    // the uv argument may itself sample: recurse on text
                    match toks[j] {
                        "(" => d += 1,
                        ")" => {
                            d -= 1;
                            if d == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    b += toks[j];
                    j += 1;
                }
                b += ", 0.0)";
                i = j + 1;
                continue;
            }
            _ => match SAMPLERS.iter().find(|s| s.0 == w) {
                Some(s) => b += s.1,
                None => b += w,
            },
        }
        i += 1;
    }
    if vertex {
        b += "\nvoid main() { wdl_main(); gl_Position = vec4(gl_Position.x, -gl_Position.y, gl_Position.w == 0.0 ? gl_Position.z * 0.5 : (gl_Position.z / gl_Position.w * 0.5 + 0.5) * gl_Position.w, gl_Position.w); }\n";
    }
    head + &b
}

// ---------------------------------------------------------------- compile + reflect

pub fn compile_glsl(src: &str, stage: Stage, varyings: &mut HashMap<String, u32>) -> Result<Module, String> {
    let expanded;
    let src = if src.contains("#channel") || src.contains("#bvh") {
        if stage != Stage::Fragment {
            return Err("#channel and #bvh require a fragment stage".into());
        }
        expanded = channels::expand(src)?;
        expanded.as_str()
    } else {
        src
    };
    let text = modernise(src, stage, varyings);
    let ns = match stage {
        Stage::Vertex => naga::ShaderStage::Vertex,
        Stage::Fragment => naga::ShaderStage::Fragment,
        Stage::Compute => naga::ShaderStage::Compute,
    };
    let m = naga::front::glsl::Frontend::default()
        .parse(&naga::front::glsl::Options::from(ns), &text)
        .map_err(|e| e.emit_to_string(&text))?;
    let info = validate(&m, &text)?;
    let wgsl =
        naga::back::wgsl::write_string(&m, &info, naga::back::wgsl::WriterFlags::empty()).map_err(|e| e.to_string())?;
    reflect(&m, &info, 0, wgsl, true)
}

/// Varyings a GLSL fragment stage reads / a vertex stage writes.
pub fn stage_inputs(src: &str) -> Vec<String> {
    split_decls(&strip_comments(src), false)
        .1
        .into_iter()
        .filter(|d| matches!(d.storage, "vin" | "fin"))
        .map(|d| d.name)
        .collect()
}
pub fn stage_outputs(src: &str) -> Vec<String> {
    split_decls(&strip_comments(src), true)
        .1
        .into_iter()
        .filter(|d| matches!(d.storage, "vout" | "fout"))
        .map(|d| d.name)
        .collect()
}

/// Compile a WGSL file; returns one module per entry point.
pub fn compile_wgsl(src: &str) -> Result<Vec<(Stage, Module)>, String> {
    let m = naga::front::wgsl::parse_str(src).map_err(|e| e.emit_to_string(src))?;
    let info = validate(&m, src)?;
    (0..m.entry_points.len())
        .map(|i| {
            let st = match m.entry_points[i].stage {
                naga::ShaderStage::Vertex => Stage::Vertex,
                naga::ShaderStage::Fragment => Stage::Fragment,
                _ => Stage::Compute,
            };
            Ok((st, reflect(&m, &info, i, src.to_string(), false)?))
        })
        .collect()
}

fn validate(m: &naga::Module, src: &str) -> Result<naga::valid::ModuleInfo, String> {
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
        .validate(m)
        .map_err(|e| e.emit_to_string(src))
}

fn scalar(s: &naga::Scalar) -> Kind {
    match s.kind {
        naga::ScalarKind::Sint => Kind::I32,
        naga::ScalarKind::Uint | naga::ScalarKind::Bool => Kind::U32,
        _ => Kind::F32,
    }
}

fn ty_of(m: &naga::Module, h: naga::Handle<naga::Type>) -> Ty {
    use naga::TypeInner as T;
    match &m.types[h].inner {
        T::Scalar(s) | T::Atomic(s) => Ty::Scalar { kind: scalar(s), n: 1 },
        T::Vector { size, scalar: s } => Ty::Scalar { kind: scalar(s), n: *size as u8 },
        T::Matrix { columns, rows, .. } => Ty::Mat { cols: *columns as u8, rows: *rows as u8 },
        T::Array { base, size, stride } => Ty::Array {
            of: Box::new(ty_of(m, *base)),
            stride: *stride,
            len: match size {
                naga::ArraySize::Constant(n) => Some(n.get()),
                _ => None,
            },
        },
        T::Struct { members, span } => Ty::Struct {
            fields: members.iter().map(|f| (f.name.clone().unwrap_or_default(), f.offset, ty_of(m, f.ty))).collect(),
            size: *span,
        },
        _ => Ty::Scalar { kind: Kind::F32, n: 1 },
    }
}

fn io(
    m: &naga::Module,
    name: Option<&String>,
    ty: naga::Handle<naga::Type>,
    b: Option<&naga::Binding>,
    out: &mut Vec<Attr>,
) {
    match (b, &m.types[ty].inner) {
        (Some(naga::Binding::Location { location, .. }), inner) => {
            let (kind, n) = match inner {
                naga::TypeInner::Scalar(s) => (scalar(s), 1),
                naga::TypeInner::Vector { size, scalar: s } => (scalar(s), *size as u8),
                _ => (Kind::F32, 4),
            };
            out.push(Attr { name: name.cloned().unwrap_or_default(), location: *location, kind, n });
        }
        (None, naga::TypeInner::Struct { members, .. }) => {
            for f in members {
                io(m, f.name.as_ref(), f.ty, f.binding.as_ref(), out)
            }
        }
        _ => {}
    }
}

fn reflect(
    m: &naga::Module,
    info: &naga::valid::ModuleInfo,
    ep: usize,
    wgsl: String,
    gl: bool,
) -> Result<Module, String> {
    let e = &m.entry_points[ep];
    let vis = match e.stage {
        naga::ShaderStage::Vertex => wgpu::ShaderStages::VERTEX,
        naga::ShaderStage::Fragment => wgpu::ShaderStages::FRAGMENT,
        _ => wgpu::ShaderStages::COMPUTE,
    };
    let mut bindings = vec![];
    for (h, g) in m.global_variables.iter() {
        let Some(b) = &g.binding else { continue };
        if info.get_entry_point(ep)[h].is_empty() {
            continue;
        }
        let ty = &m.types[g.ty];
        let size = || match &ty.inner {
            naga::TypeInner::Struct { span, .. } => *span,
            i => i.size(m.to_ctx()),
        };
        let res = match &ty.inner {
            naga::TypeInner::Sampler { comparison } => Res::Sampler { comparison: *comparison },
            naga::TypeInner::Image { dim, arrayed, class } => {
                use wgpu::TextureViewDimension as V;
                let dim = match (dim, arrayed) {
                    (naga::ImageDimension::D1, _) => V::D1,
                    (naga::ImageDimension::D2, false) => V::D2,
                    (naga::ImageDimension::D2, true) => V::D2Array,
                    (naga::ImageDimension::D3, _) => V::D3,
                    (naga::ImageDimension::Cube, false) => V::Cube,
                    _ => V::CubeArray,
                };
                match class {
                    naga::ImageClass::Depth { multi } => {
                        Res::Texture { dim, kind: TexKind::Depth, multisampled: *multi }
                    }
                    naga::ImageClass::Sampled { kind, multi } => Res::Texture {
                        dim,
                        multisampled: *multi,
                        kind: match kind {
                            naga::ScalarKind::Sint => TexKind::Sint,
                            naga::ScalarKind::Uint => TexKind::Uint,
                            _ => TexKind::Float,
                        },
                    },
                    naga::ImageClass::Storage { format, access } => Res::StorageTexture {
                        dim,
                        format: storage_format(*format)?,
                        access: if access.contains(naga::StorageAccess::LOAD | naga::StorageAccess::STORE) {
                            wgpu::StorageTextureAccess::ReadWrite
                        } else if access.contains(naga::StorageAccess::LOAD) {
                            wgpu::StorageTextureAccess::ReadOnly
                        } else {
                            wgpu::StorageTextureAccess::WriteOnly
                        },
                    },
                    naga::ImageClass::External => return Err("external textures are not supported".into()),
                }
            }
            _ => match g.space {
                naga::AddressSpace::Uniform => Res::Uniform { ty: ty_of(m, g.ty), size: size() },
                naga::AddressSpace::Storage { access } => {
                    Res::Storage { ty: ty_of(m, g.ty), writable: access.contains(naga::StorageAccess::STORE) }
                }
                _ => continue,
            },
        };
        bindings.push(Binding {
            group: b.group,
            slot: b.binding,
            name: g.name.clone().unwrap_or_default(),
            res,
            stages: vis,
        });
    }
    let (mut inputs, mut outputs) = (vec![], vec![]);
    for a in &e.function.arguments {
        io(m, a.name.as_ref(), a.ty, a.binding.as_ref(), &mut inputs)
    }
    if let Some(r) = &e.function.result {
        io(m, None, r.ty, r.binding.as_ref(), &mut outputs)
    }
    Ok(Module { wgsl, entry: e.name.clone(), bindings, inputs, outputs, workgroup: e.workgroup_size, gl })
}

fn storage_format(f: naga::StorageFormat) -> Result<wgpu::TextureFormat, String> {
    use {naga::StorageFormat as S, wgpu::TextureFormat as T};
    Ok(match f {
        S::R32Float => T::R32Float,
        S::R32Uint => T::R32Uint,
        S::R32Sint => T::R32Sint,
        S::Rg32Float => T::Rg32Float,
        S::Rgba8Unorm => T::Rgba8Unorm,
        S::Bgra8Unorm => T::Bgra8Unorm,
        S::Rgba16Float => T::Rgba16Float,
        S::Rgba32Float => T::Rgba32Float,
        S::Rgba32Uint => T::Rgba32Uint,
        f => return Err(format!("storage texture format {f:?} is not supported")),
    })
}
