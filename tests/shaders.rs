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

#[test]
fn explicit_shader_paths_and_invalid_entries() {
    use wgpudl::program::load;
    let file = |path: &str| match path {
        "fx/reduce.wgsl" => Some("@compute @workgroup_size(1) fn reduce() {}".to_owned()),
        "fx/red.frag" => Some("void main(){gl_FragColor=vec4(1.,0.,0.,1.);}".to_owned()),
        _ => None,
    };
    assert!(load(&["fx/reduce.wgsl:reduce"], true, &file, &[]).unwrap().compute.is_some());
    assert!(load(&["fx/red.frag"], false, &file, &[]).unwrap().fragment.is_some());
    for (name, compute) in [("fx/reduce.wgsl", false), ("fx/reduce.wgsl:typo", true)] {
        let msg = load(&[name], compute, &file, &[]).err().unwrap();
        assert!(msg.contains(name) && msg.contains("entry point"), "{msg}");
    }
    assert!(load(&[], false, &file, &[]).is_err());
}

#[test]
fn sibling_includes_keep_their_paths() {
    let files = |name: &str| {
        Some(
            match name {
                "ui/math.glsl" => "float ui;",
                "scene/math.glsl" => "float scene;",
                "scene/both.glsl" => "#include \"math.glsl\"\n#include \"../ui/math.glsl\"",
                _ => return None,
            }
            .into(),
        )
    };
    let result = expand_at(
        "scene/main.frag",
        "#include \"both.glsl\"\n#include \"./math.glsl\"",
        &files,
        &mut Default::default(),
    )
    .unwrap();
    assert_eq!(result, "float scene;\nfloat ui;\n");
}
