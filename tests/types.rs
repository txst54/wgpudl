use wgpudl::{lang::modules::link, vm::Vm};

fn run(src: &str) -> Result<Vec<String>, String> {
    let (p, _) = link("test.gpu", src, &|_| None)?;
    let mut vm = Vm::new(p);
    vm.main().map_err(|e| e.msg)?;
    Ok(vm.host.log)
}

#[test]
fn signatures_and_records() {
    let log = run(r#"
type Trail = Point[2]
struct Point
  x: Scalar
  y: Scalar
type Scalar = float
class Scale(by: Scalar = 2)
  let offset: int = 3
  fn apply(x: Scalar) -> Scalar = x * by + offset
fn first(values: Trail, scale: Scale = Scale()) -> float
  let p: Point = values[0]
  return scale.apply(p.x)
let ps: Trail = [Point(y: 5, x: 4), Point(6,7)]
result: float := first(ps)
print(result)
"#)
    .unwrap();
    assert_eq!(log, ["11"]);
}

#[test]
fn types_are_module_scoped() {
    let (p, _) = link(
        "main.gpu",
        r#"import a from "a.gpu"
import b from "b.gpu"
let l: a.Box = a.Box(1)
let r: b.Box = b.Box("hi")
print(l.v)
print(r.v)"#,
        &|file| Some(format!("struct Box\n  v: {}", if file == "a.gpu" { "int" } else { "string" })),
    )
    .unwrap();
    let mut vm = Vm::new(p);
    vm.main().unwrap();
    assert_eq!(vm.host.log, ["1", "hi"]);
}

#[test]
fn bad_declarations_and_calls() {
    for (source, msg) in [
        ("type A = B\ntype B = A", "recursive"),
        ("type Bad = float[0]", "positive"),
        ("struct S\n  a: int\n  a: bool", "duplicate field"),
        ("fn f(x: Typo) = x", "unknown type"),
        ("fn f(x: int) -> int = x\nf(.5)", "expected int"),
        ("fn f() -> vec2 = 1\nf()", "expected vec2"),
        ("fn f() -> int\n  print(1)\nf()", "expected int"),
        ("let x: uint = -1", "expected uint"),
        ("let x: float[3] = [1,2]", "expected float[3]"),
        ("let x: vec2[] = [(1,2),(3,4,5)]", "expected vec2[]"),
        ("fn f(x: int = false) -> int = x\nf()", "expected int"),
    ] {
        let err = run(source).unwrap_err();
        assert!(err.contains(msg), "{source}: {err}");
    }
}
