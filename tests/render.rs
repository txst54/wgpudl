use wgpudl::{
    builtins,
    lang::{parse::parse, R},
    vm::Vm,
};

fn check(src: &str) -> R<()> {
    let mut vm = Vm::new(parse(src, &builtins::find)?);
    vm.main()?;
    let frame = vm.prog.frame.clone().unwrap();
    vm.run(&frame)?;
    vm.run(&frame)?;
    Ok(())
}

#[test]
fn script_rendering() {
    check(include_str!("../examples/rings.gpu")).unwrap();
    let mut layers = Vm::new(parse(include_str!("../examples/layers.gpu"), &builtins::find).unwrap());
    layers.main().unwrap();
    layers.fire("frame", "").unwrap();
    check(include_str!("../examples/waves.gpu")).unwrap();
    check(include_str!("../examples/menger.gpu")).unwrap();
    check("let cam = camera(), cube = box()\nfn paint(normal) = abs(normal.xyz)\ndraw cube with paint\n").unwrap();
}

#[test]
fn errors_point_at_script() {
    let e = check("fn a(uv) = sample(b,uv)\nfn b(uv) = sample(a,uv)\ndraw screen with a\n").unwrap_err();
    assert_eq!(e.line, 3);
    assert!(e.msg.contains("cycle"), "{e:?}");
    let e = check("fn a(missing) = missing\ndraw screen with a\n").unwrap_err();
    assert!(e.msg.contains("missing"));
}

#[test]
fn local_render_functions() {
    check("for i in 2\n  let tint = (i,0,1)\n  draw screen with uv -> tint * uv.x\n").unwrap();
    check("class Ink(tint)\n  fn paint(uv) = tint * uv.x\nlet ink = Ink((1,0,0))\ndraw screen with ink.paint\n")
        .unwrap();
}

#[test]
fn instancing_flat_color_and_shadow_mapping() {
    check(
        r#"
let block = box(), shadow = target(64,64,"depth")
let shifts = [(-1,0,0),(1,0,0)]
fn place(pos, offset) = pos + offset
fn paint(uv, color) = color * sample(shadow, uv, .5)
draw block with place to shadow, offset: shifts
draw block with place, paint, offset: shifts, color: (1,0,0), flat: "color"
"#,
    )
    .unwrap();
    for (script, expected) in [
        (
            "let image = target(8,8,depth:false)\nfn shade(uv) = sample(image,uv,.2)\ndraw screen with shade\n",
            "with depth",
        ),
        ("let image = target(8,8,\"depth\")\nfn shade(uv) = sample(image,uv)\ndraw screen with shade\n", "depth-only"),
        ("fn shade(uv) = uv.x\ndraw screen with shade, flat: \"missing\"\n", "missing"),
    ] {
        let e = check(script).unwrap_err();
        assert!(e.msg.contains(expected), "{e:?}");
    }
}

#[test]
fn computed_varyings() {
    check(
        r#"
let light = (1, 2, 3)
fn lightDir(pos, offset) = light - pos - offset
fn normal(missing) = missing
fn shade(lightDir, normal) = dot(normalize(lightDir), normal.xyz)
draw box() with shade, offset: (0,0,1), flat: "lightDir"
draw box() with shade, lightDir: (1,0,0)
"#,
    )
    .unwrap();
    let e = check("fn value(pos) = pos.x > 0\nfn shade(value) = value\ndraw screen with shade\n").unwrap_err();
    assert!(e.msg.contains("varying `value`"), "{e:?}");
}

#[test]
fn computed_varyings_are_scoped_to_the_color_module() {
    let main = "import a from \"a.gpu\"\nimport b from \"b.gpu\"\ndraw screen with a.shade\ndraw box() with b.shade\n";
    let (prog, _) = wgpudl::lang::modules::link("entry.gpu", main, &|name| match name {
        "a.gpu" => Some("fn light(uv) = uv.x\nfn shade(light) = light\n".into()),
        "b.gpu" => Some("fn light(normal) = normal.xyz\nfn shade(light) = light.x\n".into()),
        _ => None,
    })
    .unwrap();
    let mut vm = Vm::new(prog);
    vm.main().unwrap();
    vm.run(&vm.prog.frame.clone().unwrap()).unwrap();
}

#[test]
fn records_and_pass_history() {
    check(include_str!("../examples/trails.gpu")).unwrap();
    check("fn unpack(r) = r.surface.color * r.energy\nfn shade(uv) = unpack({surface: {color: (uv, 1)}, energy: .5})\ndraw screen with shade\n").unwrap();
    let e = check("fn shade(uv) = previous(uv)\ndraw screen with shade\n").unwrap_err();
    assert!(e.msg.contains("sampled"), "{e:?}");
    let e = check("fn shade(uv) = {color: uv}.unknown\ndraw screen with shade\n").unwrap_err();
    assert!(e.msg.contains("unknown"), "{e:?}");
}

#[test]
fn share_record_helpers_with_the_cpu_and_compute() {
    let src = r#"
fn material(t) = {color: (t,t,1), amount: .5}
let a = material(2)
print(a.color.x * a.amount)
let q = [0,0,0]
gpu for i in q.len
  let m = material(i)
  q[i] = m.color.x * m.amount
fn shade(uv) = material(uv.x).color
draw screen with shade
"#;
    let mut vm = Vm::new(parse(src, &builtins::find).unwrap());
    vm.main().unwrap();
    assert_eq!(vm.host.log, ["1"]);
    vm.run(&vm.prog.frame.clone().unwrap()).unwrap();
}
