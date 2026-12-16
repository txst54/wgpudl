use wgpudl::program::{load, Program};

const SHADER: &str = r#"
#vertex
in vec2 pos;
void main(){ gl_Position = vec4(pos,0.,1.); }
#fragment
struct State { vec3 normal; vec2 uv; float weight, depth; };
#channel State history
#channel float unused
void initial() { put_history(State(vec3(1.), vec2(2.), 3., 4.)); }
void feedback() { put_history(history(vec2(.5))); }
void show() { gl_FragColor = vec4(history(vec2(.5)).normal, 1.); }
"#;
fn stage(entry: &str) -> Result<Program, String> {
    load(&[&format!("fx.glsl:{entry}")], false, &|p| (p == "fx.glsl").then(|| SHADER.into()), &[])
}

#[test]
fn channels_are_allocated_by_use() {
    let initial = stage("initial").unwrap();
    assert_eq!(initial.samples().count(), 0);
    let names = |p: &Program| {
        p.fragment.as_ref().unwrap().outputs.iter().map(|o| wgpudl::canonical(&o.name)).collect::<Vec<_>>()
    };
    let outputs = names(&initial);
    assert_eq!(outputs.len(), 2);
    let feedback = stage("feedback").unwrap();
    assert_eq!(names(&feedback), outputs);
    let samples = |p: &Program| p.samples().map(wgpudl::canonical).collect::<Vec<_>>();
    assert_eq!(samples(&feedback), outputs);
    let show = stage("show").unwrap();
    assert_eq!(samples(&show), outputs);
    assert_eq!(names(&show).len(), 1);
}

#[test]
fn bad_channel_and_entry_diagnostics() {
    assert!(stage("bad").is_err());
    assert!(stage("bad()").is_err());
    let bad = SHADER.replace("vec3 normal", "int normal");
    let msg = load(&["fx.glsl:initial"], false, &|_| Some(bad.clone()), &[]).err().unwrap();
    assert!(msg.contains("channel struct"), "{msg}");
}

#[test]
fn bvh_uses_script_fields() {
    let src = r#"
#vertex
in vec2 pos;
void main(){ gl_Position = vec4(pos,0.,1.); }
#fragment
#bvh my_scene
void main() {
    vec3 normal;
    float t = my_scene(vec3(0.), vec3(1.), 1000., normal);
    gl_FragColor = vec4(normal,t);
}
"#;
    let p = load(&[src], false, &|_| None, &[]).unwrap();
    let mut fields =
        p.slots.iter().filter(|s| s.parent.as_deref() == Some("my_scene")).map(|s| s.name.as_str()).collect::<Vec<_>>();
    fields.sort();
    assert_eq!(fields, ["boxes", "children", "faces", "points", "root"]);
}
