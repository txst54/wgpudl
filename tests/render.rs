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
