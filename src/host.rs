//! Everything the outside world feeds in or takes out: input, time, files, text.
use crate::value::*;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Pointer state, in canvas pixels with the origin at the top left.
#[derive(Clone, Default)]
pub struct Mouse {
    pub x: f64,
    pub y: f64,
    pub dx: f64,
    pub dy: f64,
    /** where the press began */
    pub sx: f64,
    pub sy: f64,
    /** last screen position */
    pub px: f64,
    pub py: f64,
    pub down: bool,
    pub button: u8,
    pub wheel: f64,
}

pub struct Text {
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub font: String,
    pub color: [f32; 4],
}

pub struct Host {
    pub time: f64,
    pub dt: f64,
    pub now: f64,
    pub frame: f64,
    pub fps: f64,
    pub key: Rc<str>,
    pub mouse: Mouse,
    pub held: HashSet<String>,
    pub size: (u32, u32),
    /// Follow the size of the page instead of a fixed canvas.
    pub fill: bool,
    pub title: Option<String>,
    pub clear: [f32; 4],
    pub antialias: bool,
    pub bottom_left: bool,
    pub files: HashMap<String, Rc<Vec<u8>>>,
    pub images: HashMap<String, (u32, u32, Rc<Vec<u8>>)>,
    pub log: Vec<String>,
    pub texts: Vec<Text>,
    pub hud: Option<String>,
    /// The most recently created camera; supplies `view`, `proj`, `eye` to shaders.
    pub camera: Option<Rc<crate::camera::Camera>>,
    /// Callbacks waiting on the clock: seconds, function, repeat?
    pub timers: Vec<(f64, V, bool)>,
    /// GPU buffers to read back, and what to do with the result.
    pub reads: Vec<(V, V)>,
}
impl Default for Host {
    fn default() -> Self {
        Host {
            time: 0.0,
            dt: 0.0,
            now: 0.0,
            frame: 0.0,
            fps: 60.0,
            key: "".into(),
            mouse: Mouse::default(),
            held: HashSet::new(),
            size: (800, 600),
            fill: false,
            title: None,
            clear: [0.0, 0.0, 0.0, 1.0],
            antialias: true,
            bottom_left: false,
            files: HashMap::new(),
            images: HashMap::new(),
            log: vec![],
            texts: vec![],
            hud: None,
            camera: None,
            timers: vec![],
            reads: vec![],
        }
    }
}
impl Host {
    pub fn text(&self, name: &str) -> Option<String> {
        self.files.get(name).map(|b| String::from_utf8_lossy(b).into_owned())
    }
    pub fn mouse_value(&self) -> V {
        let m = &self.mouse;
        V::map(vec![
            ("x", V::Num(m.x)),
            ("y", V::Num(m.y)),
            ("dx", V::Num(m.dx)),
            ("dy", V::Num(m.dy)),
            ("pos", V::v2_of(m.x, m.y)),
            ("delta", V::v2_of(m.dx, m.dy)),
            ("start", V::v2_of(m.sx, m.sy)),
            ("down", V::Bool(m.down)),
            ("button", V::str(["left", "middle", "right"][m.button.min(2) as usize])),
            ("wheel", V::Num(m.wheel)),
            ("ndc", V::v2_of(2.0 * m.x / self.size.0 as f64 - 1.0, 1.0 - 2.0 * m.y / self.size.1 as f64)),
        ])
    }
}
