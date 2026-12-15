//! The browser side: one `App` per canvas, driven by `web/wgpudl.js`.
use crate::gpu::{self, Gpu};
use crate::lang::{modules, Error};
use crate::value::*;
use crate::vm::Vm;
use std::rc::Rc;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct App {
    vm: Vm,
    sources: modules::Sources,
    name: String,
    surface: Option<(wgpu::Surface<'static>, wgpu::SurfaceConfiguration)>,
    start: f64,
    last: f64,
    canvas: Option<web_sys::HtmlCanvasElement>,
}

#[wasm_bindgen(start)]
fn init() {
    console_error_panic_hook::set_once()
}

#[wasm_bindgen]
impl App {
    /// Parse a script. Nothing runs yet: the page first loads what `wants` lists.
    #[wasm_bindgen(constructor)]
    pub fn new(name: String, src: String) -> Result<App, String> {
        Self::link(name, src, "{}")
    }
    pub fn imports(path: &str, src: &str) -> Result<String, String> {
        Ok(modules::imports(path, src)?.join("\n"))
    }
    pub fn link(name: String, src: String, files: &str) -> Result<App, String> {
        let files: std::collections::HashMap<String, String> =
            serde_json::from_str(files).map_err(|e| e.to_string())?;
        let (prog, sources) = modules::link(&name, &src, &|p| files.get(p).cloned())?;
        Ok(App { vm: Vm::new(prog), sources, name, surface: None, start: 0., last: 0., canvas: None })
    }
    pub fn embedded(&self, path: &str) -> Option<String> {
        self.vm.prog.embedded.get(path).cloned()
    }
    /// Shader names the script mentions, one per line.
    pub fn shaders(&self) -> String {
        self.vm.prog.shaders.join("\n")
    }
    /// Every other string that looks like a file.
    pub fn assets(&self) -> String {
        self.vm
            .prog
            .strings
            .iter()
            .filter(|s| {
                !s.contains(['\n', '{'])
                    && s.rsplit_once('.').is_some_and(|(_, e)| {
                        (2..=5).contains(&e.len())
                            && e.chars().all(char::is_alphanumeric)
                            && e.chars().any(char::is_alphabetic)
                    })
            })
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    }
    /// Files a shader includes.
    pub fn includes(src: &str) -> String {
        crate::shader::includes(src).join("\n")
    }
    pub fn candidates(parent: &str, name: &str) -> String {
        crate::shader::candidates(parent, name).join("\n")
    }
    pub fn file(&mut self, name: String, data: Vec<u8>) {
        self.vm.host.files.insert(name, Rc::new(data));
    }
    pub fn image(&mut self, name: String, w: u32, h: u32, data: Vec<u8>) {
        self.vm.host.images.insert(name, (w, h, Rc::new(data)));
    }

    fn fail(&self, e: Error) -> String {
        self.sources.render(e)
    }

    /// Run the top level of the script, then bring up WebGPU on the canvas.
    pub async fn start(&mut self, canvas: web_sys::HtmlCanvasElement, now: f64) -> Result<(), String> {
        (self.start, self.last) = (now, now);
        self.vm.host.now = js_sys::Date::now() / 1000.0;
        self.vm.host.size = (canvas.client_width().max(1) as u32, canvas.client_height().max(1) as u32);
        self.vm.main().map_err(|e| self.fail(e))?;
        let (w, h) = self.vm.host.size;
        canvas.set_width(w);
        canvas.set_height(h);
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::BROWSER_WEBGPU,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let surface =
            instance.create_surface(wgpu::SurfaceTarget::Canvas(canvas.clone())).map_err(|e| e.to_string())?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await
            .map_err(|_| "This browser has no WebGPU. Try a recent Chrome, Edge, Firefox or Safari.".to_string())?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_features: gpu::features(&adapter),
                required_limits: adapter.limits(),
                ..Default::default()
            })
            .await
            .map_err(|e| e.to_string())?;
        device.on_uncaptured_error(std::sync::Arc::new(|e| web_sys::console::error_1(&e.to_string().into())));
        let mut config = surface.get_default_config(&adapter, w, h).ok_or("this canvas cannot be drawn to")?;
        config.format = config.format.remove_srgb_suffix();
        surface.configure(&device, &config);
        self.surface = Some((surface, config));
        self.canvas = Some(canvas);
        let mut gpu = Gpu::new(device, queue);
        gpu.gl = self.vm.host.bottom_left;
        self.vm.gpu = Some(gpu);
        self.vm.fire("start", "").map_err(|e| self.fail(e))?;
        Ok(())
    }
    pub fn width(&self) -> u32 {
        self.vm.host.size.0
    }
    pub fn height(&self) -> u32 {
        self.vm.host.size.1
    }
    pub fn fills(&self) -> bool {
        self.vm.host.fill
    }
    pub fn title(&self) -> Option<String> {
        self.vm.host.title.clone()
    }
    pub fn resize(&mut self, w: u32, h: u32) -> Result<(), String> {
        self.vm.host.size = (w.max(1), h.max(1));
        if let Some(c) = &self.canvas {
            c.set_width(w);
            c.set_height(h)
        }
        if let Some(c) = &self.vm.host.camera {
            c.canvas.set(w as f64 / h as f64)
        }
        if let (Some((s, c)), Some(g)) = (&mut self.surface, &self.vm.gpu) {
            (c.width, c.height) = (w, h);
            s.configure(&g.device, c)
        }
        self.vm.fire("resize", "").map(|_| ()).map_err(|e| self.fail(e))
    }

    /// Advance to `now` (milliseconds) and draw.
    pub fn frame(&mut self, now: f64, clock: f64) -> Result<(), String> {
        let h = &mut self.vm.host;
        (h.time, h.dt, h.now) = ((now - self.start) / 1000.0, (now - self.last) / 1000.0, clock / 1000.0);
        if h.dt > 0.0 {
            h.fps += (1.0 / h.dt - h.fps) * 0.1
        }
        self.last = now;
        h.texts.clear();
        let (size, aa) = (h.size, h.antialias);
        if let Some(g) = &mut self.vm.gpu {
            g.resize(size.0, size.1, aa)
        }
        for (f, v) in self.vm.gpu.as_mut().map_or(vec![], |g| g.arrived()) {
            self.vm.apply(&f, &[v]).map_err(|e| self.fail(e))?;
        }
        self.vm.fire("frame", "").map_err(|e| self.fail(e))?;
        if let Some(f) = self.vm.prog.frame.clone() {
            self.vm.run(&f).map_err(|e| self.fail(e))?;
        }
        self.vm.host.frame += 1.0;
        let (Some((s, c)), Some(g)) = (&self.surface, &mut self.vm.gpu) else { return Ok(()) };
        for (b, f) in std::mem::take(&mut self.vm.host.reads) {
            g.read(&b, f).map_err(|e| self.name.clone() + ": " + &e)?
        }
        match s.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => {
                g.finish(Some((&t.texture.create_view(&Default::default()), c.format)), &self.vm.host);
                g.queue.present(t);
            }
            _ => g.finish(None, &self.vm.host),
        }
        Ok(())
    }

    pub fn key(&mut self, name: String, down: bool) -> Result<bool, String> {
        self.vm.host.now = js_sys::Date::now() / 1000.0;
        let h = &mut self.vm.host;
        h.key = name.as_str().into();
        if down {
            h.held.insert(name.clone());
        } else {
            h.held.remove(&name);
        }
        self.vm.fire(if down { "key" } else { "keyup" }, &name).map_err(|e| self.fail(e))
    }
    /// `kind` is press, release, move or wheel; `sx`/`sy` are screen coordinates, so drags survive page scrolls.
    pub fn pointer(
        &mut self,
        kind: &str,
        x: f64,
        y: f64,
        sx: f64,
        sy: f64,
        button: u8,
        wheel: f64,
    ) -> Result<bool, String> {
        self.vm.host.now = js_sys::Date::now() / 1000.0;
        let m = &mut self.vm.host.mouse;
        (m.dx, m.dy) = if kind == "move" { (sx - m.px, sy - m.py) } else { (0.0, 0.0) };
        (m.x, m.y, m.px, m.py, m.wheel) = (x, y, sx, sy, wheel);
        match kind {
            "press" => (m.down, m.button, m.sx, m.sy) = (true, button, x, y),
            "release" => (m.down, m.button) = (false, button),
            _ => {}
        }
        let (held, b) = (m.down, ["left", "middle", "right"][m.button.min(2) as usize]);
        let mut hit = self.vm.fire(kind, b).map_err(|e| self.fail(e))?;
        if kind == "move" {
            hit |= self.vm.fire(if held { "drag" } else { "hover" }, b).map_err(|e| self.fail(e))?
        }
        Ok(hit)
    }

    /// New timers since the last call, as [seconds, repeat, id] triples.
    pub fn timers(&mut self) -> Vec<f64> {
        let mut out = vec![];
        for (t, f, r) in std::mem::take(&mut self.vm.host.timers) {
            self.vm.callbacks.push(f);
            out.extend([t, r as u8 as f64, (self.vm.callbacks.len() - 1) as f64])
        }
        out
    }
    /// Fire a timer; false stops a repeating one.
    pub fn tick(&mut self, id: usize) -> Result<bool, String> {
        self.vm.host.now = js_sys::Date::now() / 1000.0;
        let f = self.vm.callbacks[id].clone();
        self.vm.apply(&f, &[]).map(|v| !matches!(v, V::Bool(false))).map_err(|e| self.fail(e))
    }

    /// Text drawn this frame: JSON [[text, x, y, font, css colour], ...]
    pub fn texts(&self) -> String {
        serde_json::to_string(
            &self
                .vm
                .host
                .texts
                .iter()
                .map(|t| {
                    (
                        &t.text,
                        t.x,
                        t.y,
                        &t.font,
                        format!(
                            "rgba({},{},{},{})",
                            t.color[0] * 255.0,
                            t.color[1] * 255.0,
                            t.color[2] * 255.0,
                            t.color[3]
                        ),
                    )
                })
                .collect::<Vec<_>>(),
        )
        .unwrap()
    }
    pub fn hud(&self) -> Option<String> {
        self.vm.host.hud.clone()
    }
    pub fn logs(&mut self) -> String {
        std::mem::take(&mut self.vm.host.log).join("\n")
    }
    /// Sliders and menus: JSON [{name, label, value, min, max, options}, ...]
    pub fn params(&mut self) -> String {
        serde_json::to_string(&self.vm.params()).unwrap()
    }
    pub fn set(&mut self, name: &str, value: f64) -> Result<bool, String> {
        self.vm.set_param(name, value).map_err(|e| self.fail(e))
    }
}
