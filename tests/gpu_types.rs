use wgpudl::{
    builtins,
    lang::{parse::parse, R},
    vm::Vm,
};

fn check(source: &str) -> R<()> {
    let mut vm = Vm::new(parse(source, &builtins::find)?);
    vm.main()?;
    for _ in 0..2 {
        vm.fire("frame", "")?;
        if let Some(frame) = vm.prog.frame.clone() {
            vm.run(&frame)?;
        }
    }
    Ok(())
}

#[test]
fn signatures_apply_to_vertex_varying_fragment_and_nested_calls() {
    check(
        r#"
type RGB = vec3
struct Material
  color: RGB
  layer: int
fn project(pos: vec2) -> vec2 = pos
fn tint(uv: vec2) -> RGB = (uv, 1)
fn surface(m: Material, gain: float) -> RGB = m.color * gain * m.layer
fn shade(tint: RGB) -> RGB
  let m: Material = Material(tint, 2)
  return surface(m, 1)
draw screen with project, shade
"#,
    )
    .unwrap();
}

#[test]
fn local_arrays_preserve_record_and_numeric_types() {
    check(
        r#"
struct Spot
  p: vec2
  strength: float
fn total(spots: Spot[2]) -> float
  let s: float = 0
  for spot in spots
    s += spot.p.x * spot.strength
  return s + spots[0].strength
fn shade(uv: vec2) -> float
  let v: Spot[2] = [Spot(uv, 1), Spot(uv, .25)]
  v[0].strength += .5
  v[1] = Spot(uv, .125)
  return total(v) / v.len
draw screen with shade
"#,
    )
    .unwrap();
}

const RECORDS: &str = r#"
struct Light
  rgb: vec3
  power: float
let key = Light((1,0,0), 2)
let lights: Light[] = [key, Light((0,1,0), 3)]
let out = [0,0]
fn amount(l: Light) -> float = l.power * (l.rgb.x + 2*l.rgb.y)
on frame
  gpu for i, light in lights
    out[i] = amount(light) + amount(lights[i]) + amount(key)
"#;

#[test]
fn named_record_columns_work_in_render_and_compute() {
    check(RECORDS).unwrap();
    check(&format!(
        "{RECORDS}
fn shade(uv: vec2) -> float
  let total: float = 0
  for light in lights
    total += amount(light)
  return total + amount(lights[0]) + amount(key)
draw screen with shade
"
    ))
    .unwrap();
}

#[test]
fn invalid_types_are_script_errors() {
    for (script, expected) in [
        ("fn shade(uv: vec3) -> float = uv.x", "vec3"),
        ("fn shade(uv: vec2) -> vec3 = uv", "vec3"),
        ("fn shade(uv: vec2) -> float\n  let k: bool = 1\n  return k", "bool"),
        ("fn shade(uv: vec2) -> float\n  let k: float[3] = [1, 2]\n  return k[0]", "3"),
        ("fn shade(uv: vec2) -> float\n  let a = uv.x", "return"),
        ("fn shade(uv: vec2) -> void = uv.x", "void"),
        ("fn shade(uv: vec2) -> float\n  if uv.x > 0: return 1", "return"),
        ("fn shade(uv: vec2) -> float\n  let i: int = 0\n  i += .5\n  return i", "int"),
        ("fn shade(uv: vec2) -> double = uv.x", "double"),
        ("struct Hit\n  n: vec3\nfn shade(uv: vec2) -> float = Hit(uv).n.x", "vec3"),
    ] {
        let err = check(&format!("{script}\ndraw screen with shade\n")).unwrap_err();
        assert!(err.line > 0 && err.msg.contains(expected), "{script}: {err:?}");
    }
}

#[cfg(feature = "cli")]
#[test]
fn read_back_record_columns() {
    use wgpudl::{
        gpu::{features, Gpu},
        value::V,
    };
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: features(&adapter),
        required_limits: adapter.limits(),
        ..Default::default()
    }))
    .unwrap();
    let mut vm = Vm::new(parse(RECORDS, &builtins::find).unwrap());
    vm.main().unwrap();
    vm.gpu = Some(Gpu::new(device, queue));
    for _ in 0..2 {
        vm.fire("frame", "").unwrap();
        let gpu = vm.gpu.as_mut().unwrap();
        let i = vm.prog.globals.iter().position(|s| &**s == "out").unwrap();
        gpu.read(&vm.globals[i], V::str("out")).unwrap();
        gpu.finish(None, &vm.host);
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let V::List(values) = gpu.arrived().pop().unwrap().1 else { panic!() };
        let results = values.data.borrow().iter().map(|v| v.num().unwrap()).collect::<Vec<_>>();
        assert_eq!(results, [6., 14.]);
    }
}
