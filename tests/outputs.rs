use wgpudl::{
    lang::{modules::link, Error, R},
    vm::Vm,
};

fn check(src: &str) -> R<()> {
    let (p, _) = link("app.gpu", src, &|_| None).map_err(|s| Error::new(0, s))?;
    let mut vm = Vm::new(p);
    vm.main()?;
    let frame = vm.prog.frame.clone().unwrap();
    vm.run(&frame)?;
    Ok(())
}

#[test]
fn nested_outputs_and_history() {
    check(include_str!("../examples/echo.gpu")).unwrap();
    check(
        r#"
struct Hit
  normal: vec3
  visible: bool
  id: int
struct Scene
  hits: Hit[2]
  transform: mat3
let basis = mat3()
fn geometry(uv: vec2) -> Scene
  let hit = Hit((uv, 1), true, 3)
  return Scene([hit, hit], basis)
fn lighting(uv: vec2) -> vec3
  let g = sample(geometry, uv)
  return g.transform * g.hits[1].normal if g.hits[0].visible else vec3(0)
draw screen with lighting
"#,
    )
    .unwrap();
}

#[test]
fn shared_data_and_temporal_edges() {
    check(
        r#"
struct State
  point: vec2
  energy: float
fn a(uv: vec2) -> State = State(uv, history(b, uv).energy + 1)
fn b(uv: vec2) -> State = sample(a, uv)
fn c(uv: vec2) -> float = sample(a, uv).energy + sample(b, uv).energy
draw screen with c
"#,
    )
    .unwrap();
    check(
        r#"
fn taps(uv: vec2) -> vec2[3] = [uv, uv * 2, uv * 3]
fn shade(uv: vec2) -> float = sample(taps, uv)[2].x
draw screen with shade
"#,
    )
    .unwrap();
}

#[test]
fn mesh_target_layout() {
    check(
        r#"
struct Surface
  point: vec3
  normal: vec3
fn geometry(pos: vec3, normal: vec4) -> Surface = Surface(pos, normal.xyz)
let g = target(128, 128, layout: geometry)
draw box() with geometry to g
draw screen with uv -> abs(sample(g, uv).normal)
"#,
    )
    .unwrap();
}

#[test]
fn invalid_outputs_are_script_errors() {
    for (source, expected) in [
        ("draw screen with produce", "target(layout:"),
        ("let g = target(4,4)\ndraw screen with produce to g", "matching"),
        ("let g = target(4,4,format: \"rgba8\", layout: produce)\ndraw screen with produce to g", "format"),
        ("fn other(uv) -> float = 1\nlet g = target(layout: produce)\ndraw screen with other to g", "matching"),
        ("fn bad(uv) -> float[] = [1,2]\ndraw screen with uv -> sample(bad,uv)[0]", "fixed-size"),
        ("fn huge(uv) -> float[33] = [1]\ndraw screen with uv -> sample(huge,uv)[0]", "eight"),
        ("fn bad(uv) = {a: uv}\ndraw screen with uv -> sample(bad, uv).rgb", "declare a return type"),
        ("fn looped(uv) -> Data = sample(looped,uv)\ndraw screen with uv -> sample(looped,uv).color", "cycle"),
    ] {
        let source = format!("struct Data\n  color: vec3\nfn produce(uv: vec2) -> Data = Data((uv,1))\n{source}");
        let e = check(&source).unwrap_err();
        assert!(e.msg.contains(expected), "{source}: {e:?}");
    }
}
