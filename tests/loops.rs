use wgpudl::{builtins, lang::parse::parse, vm::Vm};

const SCRIPT: &str = r#"
let a = [1,2,3,4], b = [0,0], pairs = [(0,1,1),(1,2,1),(2,3,1)]
let pts = [(0,0),(1,0),(2,0),(5,0)], hits = [0,0,0,0]
let skip = [[0],[1],[2],[3]]
// Cells (0,5) and (-1,4) share a bucket in the minimum 31-bucket table.
let point = [(0,5)], visits = [0,0]
fn twice(x) = 2*x
on frame
  gpu for i in a.len: a[i] = twice(a[(i+1)%4])
  gpu for x,y,d in pairs
    a[x] = a[x]+d
    a[y] = a[y]-d
  gpu for i in 4: b[i%2] += a[i]
  gpu for i in 4
    for j in near(pts,pts[i],1.1)
      if j in skip[i]: continue
      hits[i] += 1
  gpu for i in 2
    if i == 0
      for j in near(point,point[0],1): visits[i] += 1
    else
      for j in near(point,point[0],1,buckets: true): visits[i] += 1
"#;

fn vm(src: &str) -> Vm {
    let mut vm = Vm::new(parse(src, &builtins::find).unwrap());
    vm.main().unwrap();
    vm
}

#[test]
fn infer_and_validate() {
    let mut vm = vm(SCRIPT);
    for _ in 0..2 {
        vm.fire("frame", "").unwrap();
    }
    for src in [
        wgpudl::kernel::build_grid(2),
        wgpudl::kernel::build_grid(3),
        wgpudl::kernel::apply_sums(wgpudl::kernel::T::V(3), 3),
    ] {
        wgpudl::shader::compile_wgsl(&src).unwrap();
    }
}

#[test]
fn reject_races() {
    let mut vm = vm("let a = [1,2]\non frame\n  gpu for i in 2: a[0] = i\n");
    let e = vm.fire("frame", "").unwrap_err();
    assert_eq!(e.line, 3);
    assert!(e.msg.contains("several iterations"), "{e:?}");
}

#[test]
fn param_range() {
    let mut vm = vm("param speed = 2 in -5..5\n");
    let p = &vm.params()[0];
    assert_eq!(p["value"], 2.);
    assert_eq!(p["min"], -5.);
    assert_eq!(p["max"], 5.);
}

#[cfg(feature = "cli")]
#[test]
fn compute_readback() {
    use wgpudl::{
        gpu::{features, Gpu},
        value::V,
    };
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let (d, q) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: features(&adapter),
        required_limits: adapter.limits(),
        ..Default::default()
    }))
    .unwrap();
    let mut vm = vm(SCRIPT);
    vm.gpu = Some(Gpu::new(d, q));
    for frame in 1..=2 {
        vm.fire("frame", "").unwrap();
        let g = vm.gpu.as_mut().unwrap();
        for name in ["a", "b", "hits", "visits"] {
            let i = vm.prog.globals.iter().position(|s| &**s == name).unwrap();
            g.read(&vm.globals[i], V::str(name)).unwrap();
        }
        g.finish(None, &vm.host);
        g.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let results = g.arrived();
        assert_eq!(results.len(), 4);
        for (key, data) in results {
            let V::List(l) = data else { panic!() };
            let nums = l.data.borrow().iter().map(|x| x.num().unwrap() as i32).collect::<Vec<_>>();
            let expected = match (key.to_string().as_str(), frame) {
                ("a", 1) => vec![5, 6, 8, 1],
                ("a", 2) => vec![13, 16, 2, 9],
                ("b", 1) => vec![13, 7],
                ("b", 2) => vec![28, 32],
                ("visits", _) => vec![frame, 2 * frame],
                ("hits", _) => vec![frame, 2 * frame, frame, 0],
                _ => panic!("{key}"),
            };
            assert_eq!(nums, expected, "{key} on frame {frame}");
        }
    }
}
