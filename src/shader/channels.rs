//! A channel is a per-pixel value shared by passes. Expand it before dead-code elimination,
//! so an entry that only reads a channel binds no outputs, and vice versa.
use super::{strip_comments, tokens};
use std::collections::HashSet;

pub(super) fn ident(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

fn width(ty: &str) -> Option<usize> {
    match ty {
        "float" => Some(1),
        "vec2" => Some(2),
        "vec3" => Some(3),
        "vec4" => Some(4),
        _ => None,
    }
}

// Flatten a named struct in declaration order. A field may straddle two RGBA attachments.
fn fields(src: &str, ty: &str) -> Result<Vec<(String, usize)>, String> {
    if let Some(n) = width(ty) {
        return Ok(vec![(String::new(), n)]);
    }
    let t = tokens(src).into_iter().filter(|w| !w.trim().is_empty()).collect::<Vec<_>>();
    let i = t
        .windows(3)
        .position(|w| w == ["struct", ty, "{"])
        .ok_or_else(|| format!("#channel needs a float, vector or previously defined struct, got `{ty}`"))?;
    let mut t = &t[i + 3..];
    let mut out = vec![];
    while t.first() != Some(&"}") {
        let Some(n) = t.first().and_then(|s| width(s)) else {
            return Err(format!("channel struct `{ty}` supports float and vec2/3/4 fields only"));
        };
        t = &t[1..];
        loop {
            let [name, delimiter, rest @ ..] = t else {
                return Err(format!("incomplete channel struct `{ty}`"));
            };
            if !ident(name) || !matches!(*delimiter, ";" | ",") {
                return Err(format!("invalid channel field in `{ty}`, expected a scalar or vector member"));
            }
            out.push((format!(".{name}"), n));
            t = rest;
            if *delimiter == ";" {
                break;
            }
        }
    }
    if out.is_empty() {
        return Err(format!("empty channel struct `{ty}`"));
    }
    Ok(out)
}

pub(super) fn expand(src: &str) -> Result<String, String> {
    let src = strip_comments(src);
    let mut out = String::new();
    let mut channels = HashSet::new();
    for line in src.lines() {
        let mut words = line.split_whitespace();
        let directive = words.next();
        if directive == Some("#bvh") {
            let (Some(name), None) = (words.next(), words.next()) else {
                return Err("expected `#bvh name`".into());
            };
            if !ident(name) || !channels.insert(name) {
                return Err(format!("invalid or repeated tree `{name}`"));
            }
            out += &include_str!("../../std/bvh.glsl").replace("NAME", name);
            continue;
        }
        if directive != Some("#channel") {
            out += line;
            out.push('\n');
            continue;
        }
        let (Some(ty), Some(name), None) = (words.next(), words.next(), words.next()) else {
            return Err("expected `#channel Type name`".into());
        };
        if !ident(name) || !ident(ty) || !channels.insert(name) {
            return Err(format!("invalid or repeated channel `{name}`"));
        }
        let members = fields(&out, ty)?;
        let mut components = vec![];
        let mut loads = vec![];
        for (member, n) in members {
            let mut from = vec![];
            for component in 0..n {
                let k = components.len();
                from.push(format!("p{}.{}", k / 4, &"xyzw"[k % 4..k % 4 + 1]));
                let suffix = if n == 1 { "" } else { [".x", ".y", ".z", ".w"][component] };
                components.push(format!("value{member}{suffix}"));
            }
            loads.push(if n == 1 { from.remove(0) } else { format!("vec{n}({})", from.join(",")) });
        }
        let mut read = format!("{ty} {name}(vec2 uv) {{\n");
        let mut write = format!("void put_{name}({ty} value) {{\n");
        for (i, chunk) in components.chunks(4).enumerate() {
            let id = format!("wdl_channel_{name}_{i}");
            out += &format!("uniform sampler2D u_{id};\nout vec4 out_{id};\n");
            read += &format!("vec4 p{i} = texture(u_{id},uv);\n");
            let mut values = chunk.to_vec();
            values.resize(4, "0.0".to_string());
            write += &format!("out_{id}=vec4({});\n", values.join(","));
        }
        out += &format!("{read}return {ty}({});\n}}\n{write}}}\n", loads.join(","));
    }
    Ok(out)
}
