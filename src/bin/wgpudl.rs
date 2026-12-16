//! Headless frame capture for sketches using local shader and data files.
use std::{fs, path::Path, rc::Rc};
use wgpudl::{
    gpu::{self, Gpu},
    lang::{modules, Error},
    vm::Vm,
};

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let name = args.next().ok_or("usage: wgpudl sketch.gpu [output.png] [frames]")?;
    let output = args.next().unwrap_or_else(|| "frame.png".into());
    let frames: usize = args.next().unwrap_or_else(|| "1".into()).parse()?;
    if frames == 0 {
        return Err("expected at least one frame".into());
    }
    let dir = Path::new(&name).parent().unwrap();
    let src = fs::read_to_string(&name)?;
    let (prog, sources) = modules::link(&name, &src, &|p| fs::read_to_string(dir.join(p)).ok())?;
    let fail = |e: Error| sources.render(e);
    let mut vm = Vm::new(prog);
    fn load(dir: &Path, path: &Path, vm: &mut Vm) -> std::io::Result<()> {
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                load(dir, &entry.path(), vm)?
            } else if entry.file_type()?.is_file() {
                let key = entry.path().strip_prefix(dir).unwrap().to_string_lossy().replace('\\', "/");
                vm.host.files.entry(key).or_insert(Rc::new(fs::read(entry.path())?));
            }
        }
        Ok(())
    }
    if dir.join("shaders").is_dir() {
        load(dir, &dir.join("shaders"), &mut vm)?
    }
    for raw in vm.prog.strings.iter().chain(&vm.prog.shaders) {
        let s = raw
            .split_once(':')
            .filter(|(path, _)| path.ends_with(".wgsl") || path.ends_with(".glsl"))
            .map_or(raw.as_str(), |(path, _)| path);
        if s.contains('.') && !s.contains('\n') && dir.join(s).is_file() {
            vm.host.files.entry(s.to_string()).or_insert(Rc::new(fs::read(dir.join(s))?));
        }
    }
    // Follow explicit shader dependencies outside the conventional shaders/ directory.
    let mut pending = vm.prog.shaders.iter().map(|s| s.split(':').next().unwrap().to_string()).collect::<Vec<_>>();
    let mut seen = std::collections::HashSet::new();
    while let Some(path) = pending.pop() {
        if !seen.insert(path.clone()) {
            continue;
        }
        let Some(source) = vm.host.text(&path) else { continue };
        for name in wgpudl::shader::includes(&source) {
            for key in wgpudl::shader::candidates(&path, &name) {
                if !vm.host.files.contains_key(&key) {
                    let Ok(data) = fs::read(dir.join(&key)) else { continue };
                    vm.host.files.insert(key.clone(), Rc::new(data));
                }
                pending.push(key);
                break;
            }
        }
    }
    vm.main().map_err(fail)?;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: adapter.limits(),
        required_features: gpu::features(&adapter),
        ..Default::default()
    }))?;
    let (w, h) = vm.host.size;
    if let Some(c) = &vm.host.camera {
        c.canvas.set(w as f64 / h as f64)
    }
    let mut g = Gpu::new(device, queue);
    g.gl = vm.host.bottom_left;
    let tex = g.device.create_texture(&wgpu::TextureDescriptor {
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::RENDER_ATTACHMENT,
        dimension: wgpu::TextureDimension::D2,
        mip_level_count: 1,
        sample_count: 1,
        label: None,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = tex.create_view(&Default::default());
    g.resize(w, h, vm.host.antialias);
    vm.gpu = Some(g);
    vm.fire("start", "").map_err(fail)?;
    vm.fire("resize", "").map_err(fail)?;
    for i in 0..frames {
        vm.host.dt = 0.016;
        vm.host.frame = i as f64;
        vm.host.time = (i + 1) as f64 * vm.host.dt;
        vm.host.now = vm.host.time;
        for (f, v) in vm.gpu.as_mut().unwrap().arrived() {
            vm.apply(&f, &[v]).map_err(fail)?;
        }
        vm.fire("frame", "").map_err(fail)?;
        if let Some(f) = vm.prog.frame.clone() {
            vm.run(&f).map_err(fail)?;
        }
        let g = vm.gpu.as_mut().unwrap();
        for (b, f) in vm.host.reads.drain(..) {
            g.read(&b, f)?
        }
        g.finish(Some((&view, tex.format())), &vm.host);
        g.device.poll(wgpu::PollType::wait_indefinitely())?;
        for line in vm.host.log.drain(..) {
            println!("{line}")
        }
    }
    let g = vm.gpu.unwrap();
    let pitch = (4 * w).next_multiple_of(256);
    let buf = g.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: pitch as u64 * h as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut enc = g.device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(pitch), rows_per_image: None },
        },
        tex.size(),
    );
    g.queue.submit([enc.finish()]);
    let (send, recv) = std::sync::mpsc::channel();
    buf.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = send.send(r);
    });
    g.device.poll(wgpu::PollType::wait_indefinitely())?;
    recv.recv()??;
    let pixels = buf
        .slice(..)
        .get_mapped_range()?
        .chunks_exact(pitch as usize)
        .flat_map(|row| row[..4 * w as usize].iter().copied())
        .collect::<Vec<_>>();
    let mut png = png::Encoder::new(fs::File::create(output)?, w, h);
    png.set_color(png::ColorType::Rgba);
    png.write_header()?.write_image_data(&pixels)?;
    Ok(())
}
