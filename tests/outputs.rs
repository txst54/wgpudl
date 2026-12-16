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

#[test]
fn fragment_coordinates_and_local_scratch_arrays() {
    check(
        r#"
struct Entry
  samplePoint: vec3
  weight: float
fn locate() -> vec3 = fragCoord
fn gather(uv: vec2) -> Entry
  let data: Entry[17] = fill(17, Entry(locate(), .5))
  let index = floor(uv.x * 16)
  data[index].weight += .5
  return data[index]
fn output(uv: vec2) -> vec3 = unit(sample(gather, uv).samplePoint + fragCoord)
draw screen with output
"#,
    )
    .unwrap();
    for (src, msg) in [
        ("let coord = fragCoord\ndraw screen with uv -> coord", "fragment"),
        ("fn vertex(pos) = fragCoord\ndraw screen with vertex, uv -> uv.x", "fragment"),
        ("fn shade(uv) = fill(width, 0)[0]\ndraw screen with shade", "constant length"),
        ("fn shade(uv) = fill(0, 0)[0]\ndraw screen with shade", "length"),
    ] {
        assert!(check(src).unwrap_err().msg.contains(msg), "{src}");
    }
}

#[test]
fn script_bvh_is_shared_between_host_and_gpu() {
    let (p, _) = link(
        "app.gpu",
        r#"
import tree from "tree.gpu"
tree.nodes = bvh([(-1,-1,0),(1,-1,0),(0,1,0),(-1,-1,2),(1,-1,2),(0,1,2)])
fn cast(p: vec2) -> float = tree.nearest((p,-1), (0,0,1), 10).t
print(cast((0,0)))
print(cast((3,3)))
draw screen with uv -> cast(uv)
"#,
        &|_| Some(include_str!("../std/bvh.gpu").into()),
    )
    .unwrap();
    let mut vm = Vm::new(p);
    vm.main().unwrap();
    assert_eq!(vm.host.log, ["1", "10"]);
    vm.run(&vm.prog.frame.clone().unwrap()).unwrap();
}
