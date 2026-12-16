use wgpudl::{lang::modules::link, program::load, shader::expand_at};

#[test]
fn shared_records_pack_in_order_once_per_stage() {
    let (prog, _) = link(
        "app.gpu",
        r#"
type Color = vec3
struct Sample
  light: Color
  weight: float
  age: float
let tint: Color = (1, 1, 1)
shader lighting = """
#type Sample
#uniform tint
Sample shade() { return Sample(tint, 1., 2.); }
"""
shader fx = """
#vertex
in vec2 pos;
void main() { gl_Position = vec4(pos, 0., 1.); }
#fragment
#include "lighting.glsl"
#channel Sample history
void main() { put_history(shade()); }
"""
"#,
        &|_| None,
    )
    .unwrap();
    let source = |p: &str| prog.embedded.get(p).cloned();
    let path = "shaders/fx.glsl";
    let glsl = expand_at(path, &prog.embedded[path], &source, &mut Default::default()).unwrap();
    assert_eq!(glsl.matches("struct Sample { vec3 light; float weight; float age; };").count(), 1);
    let program = load(&[path], false, &source, &[]).unwrap();
    assert_eq!(program.fragment.unwrap().outputs.len(), 2);
    assert!(program.slots.iter().any(|s| s.name == "tint"));
}

#[test]
fn types_and_uniforms_follow_the_shader_namespace() {
    let (prog, _) = link("app.gpu", "import a from \"a.gpu\"\nimport b from \"b.gpu\"", &|path| {
        let (ty, init) = if path == "a.gpu" { ("float", "1") } else { ("vec3", "(1, 2, 3)") };
        Some(format!(
            r#"
struct Data
  x: {ty}
struct Container
  data: Data[2]
let scale: {ty} = {init}
shader fx = """
#uniform scale
#type Container
"""
"#
        ))
    })
    .unwrap();
    for (scope, ty) in [("a", "float"), ("b", "vec3")] {
        let path = format!("shaders/{scope}.fx.glsl");
        let glsl = expand_at(&path, &prog.embedded[&path], &|p| prog.embedded.get(p).cloned(), &mut Default::default())
            .unwrap();
        assert!(glsl.contains(&format!("uniform {ty} scale;")));
        assert!(glsl.contains(&format!("struct Data {{ {ty} x; }};\nstruct Container {{ Data data[2]; }};")));
    }
}

#[test]
fn invalid_bridge_reports_the_shader_and_field() {
    for (line, expected) in
        [("#type Unknown", "Unknown"), ("#type Invalid", "Invalid.label"), ("#uniform undeclared", "undeclared")]
    {
        let src = format!("struct Invalid\n  label: string\nshader fx = \"\"\"\n{line}\n\"\"\"");
        let msg = link("app.gpu", &src, &|_| None).err().unwrap();
        assert!(msg.contains("shaders/fx.glsl") && msg.contains(expected), "{msg}");
    }
}
