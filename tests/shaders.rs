//! Every shader from the WebGL projects must survive the GLSL ES -> WGSL front-end unedited.
use std::collections::HashMap;
use wgpudl::shader::*;

#[test]
fn legacy_glsl_compiles() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/shaders");
    let mut names: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    names.sort();
    let mut bad = 0;
    for f in names.iter().filter(|p| p.extension().is_some_and(|x| x == "frag")) {
        let mut vs = f.with_extension("vert");
        if !vs.exists() {
            vs = format!("{dir}/pt_pathTracer.vert").into()
        }
        let mut v = HashMap::new();
        for (p, s) in [(&vs, Stage::Vertex), (f, Stage::Fragment)] {
            let src = std::fs::read_to_string(p).unwrap();
            match compile_glsl(&src, s, &mut v) {
                Ok(m) => println!(
                    "ok   {:?}: {} bindings, {} in, {} out",
                    p.file_name().unwrap(),
                    m.bindings.len(),
                    m.inputs.len(),
                    m.outputs.len()
                ),
                Err(e) => {
                    bad += 1;
                    println!("FAIL {:?}: {}", p.file_name().unwrap(), e.chars().take(900).collect::<String>())
                }
            }
        }
    }
    assert_eq!(bad, 0);
}
