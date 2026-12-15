use wgpudl::{lang::modules::link, vm::Vm};
#[test]
fn nested_aliases_and_globals() {
    let (p, _) = link(
        "app.gpu",
        r#"import a from "a/main.gpu"
import b from "b/main.gpu"
import "shared.gpu"
import "./shared.gpu"
let result = a.shade(3) + b.shade(4) + shared
print(result)
"#,
        &|path| {
            Some(
                match path {
                    "a/main.gpu" => "import \"../factor.gpu\"\nlet y = 1\nfn shade(x) = factor*x + y",
                    "factor.gpu" => "let factor = 3",
                    "b/main.gpu" => "let y = 2\nfn shade(y) = y * 2",
                    "shared.gpu" => "let shared = 2\nprint(shared)",
                    _ => return None,
                }
                .into(),
            )
        },
    )
    .unwrap();
    let mut vm = Vm::new(p);
    vm.main().unwrap();
    assert_eq!(vm.host.log, ["2", "20"]);
}
#[test]
fn scoped_shaders() {
    let (p, _) = link(
        "main.gpu",
        r#"import a from "a/main.gpu"
import b from "b/main.gpu"
draw screen with a.paint
draw screen with b.paint
"#,
        &|_| Some("shader paint = \"paint.frag\"".into()),
    )
    .unwrap();
    assert_eq!(p.shaders, ["a/paint.frag", "b/paint.frag"]);
    let (p, _) = link(
        "main.gpu",
        r#"shader paint = """
void main() {gl_FragColor=vec4(1.);}
"""
draw screen with paint"#,
        &|_| None,
    )
    .unwrap();
    assert_eq!(p.shaders, ["shaders/paint.glsl"]);
    assert!(p.embedded.contains_key("shaders/paint.glsl"));
}
#[test]
fn diagnostics() {
    for (body, msg) in
        [("import \"main.gpu\"", "cycle"), ("let x = typo", "sub.gpu:1"), ("import \"../bad.gpu\"", "escapes")]
    {
        let e = link("main.gpu", "import \"sub.gpu\"", &|_| Some(body.to_owned())).err().unwrap();
        assert!(e.contains(msg), "{e}");
    }
}
