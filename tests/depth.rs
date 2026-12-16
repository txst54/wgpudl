//! Render the same mesh twice with independent instance depths. Only the right
//! instance passes the comparison. Both triangles must use their first color.
#![cfg(feature = "cli")]

use std::{env, fs, io::Cursor, process};

const SCRIPT: &str = r#"
canvas(32, 16, antialias: false, clear: (0,0,0,1))
let shadow = target(32, 16, "depth")
let quad = mesh(pos: [(-.4,-.8),(.4,-.8),(.4,.8),(-.4,.8)], color: [(1,0,0),(0,0,1),(0,0,1),(0,0,1)], index: [0,1,2,0,2,3])
let shifts = [(-.5,.25),(.5,.75)]
fn place(pos, offset) = (pos.x + offset.x, pos.y, offset.y, 1)
fn paint(pos, offset, color)
  let uv = ((pos.x + offset.x, -pos.y) + 1) / 2
  return color + (0,sample(shadow,uv,.5),0)
draw quad with place to shadow, offset: shifts
draw quad with place, paint, flat: "color", offset: shifts
"#;

#[test]
fn instanced_shadow_pixels() {
    let dir = env::temp_dir().join(format!("wgpudl-depth-{}", process::id()));
    fs::create_dir(&dir).unwrap();
    let script = dir.join("shadow.gpu");
    let image = dir.join("shadow.png");
    fs::write(&script, SCRIPT).unwrap();
    let output = process::Command::new(env!("CARGO_BIN_EXE_wgpudl")).arg(&script).arg(&image).output().unwrap();
    let bytes = fs::read(&image);
    fs::remove_dir_all(dir).unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let mut reader = png::Decoder::new(Cursor::new(bytes.unwrap())).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!((info.width, info.height), (32, 16));
    for y in [5, 10] {
        let sample = |x: usize| &pixels[4 * (32 * y + x)..4 * (32 * y + x + 1)];
        assert_eq!(sample(8), [255, 0, 0, 255]);
        assert_eq!(sample(16), [0, 0, 0, 255]);
        assert_eq!(sample(24), [255, 255, 0, 255]);
    }
}
