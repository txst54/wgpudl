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
