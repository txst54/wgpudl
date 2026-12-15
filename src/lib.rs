//! wgpudl: a small language for GPU programs. Scripts hold the maths and the draws; shaders are reflected to work out the rest.
pub mod builtins;
pub mod camera;
pub mod geo;
pub mod gpu;
pub mod host;
pub mod kernel;
pub mod lang;
pub mod math;
pub mod ops;
pub mod program;
pub mod random;
pub mod rig;
pub mod shader;
pub mod topology;
pub mod value;
pub mod vm;
#[cfg(target_arch = "wasm32")]
pub mod web;

/// `uLightPos`, `lightPos`, `LIGHT_POS`, `out_LightPos` -> `lightpos`.
pub fn canonical(n: &str) -> String {
    let mut s = n;
    for p in ["out_", "in_", "u_", "a_", "v_", "i_"] {
        if let Some(r) = s.strip_prefix(p) {
            s = r;
            break;
        }
    }
    if s.len() == n.len() {
        let b = s.as_bytes();
        for p in ["out", "u", "a", "v", "m", "i"] {
            if s.starts_with(p) && b.len() > p.len() && b[p.len()].is_ascii_uppercase() {
                s = &s[p.len()..];
                break;
            }
        }
    }
    let c: String = s.chars().filter(|c| *c != '_').collect::<String>().to_lowercase().replace("position", "pos");
    match c.as_str() {
        "vertpos" | "vertexpos" | "pos" => "pos".into(),
        "norm" | "normal" | "vertnormal" => "normal".into(),
        "texcoord" | "uv" | "texcoords" | "vertuv" => "uv".into(),
        "color" | "colour" | "vertcolor" | "col" => "color".into(),
        _ => c,
    }
}
