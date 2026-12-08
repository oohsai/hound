//! Draws Hound's app icon (a magnifying glass on a gradient tile) to a 1024×1024 PNG.
//! Usage: cargo run --example make_icon -- out.png

use std::{env, fs::File, io::BufWriter};

fn smooth(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Signed distance to a rounded box centred at the origin.
fn rounded_box(px: f32, py: f32, half: f32, radius: f32) -> f32 {
    let (qx, qy) = (px.abs() - half + radius, py.abs() - half + radius);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius
}

fn main() {
    let out = env::args().nth(1).unwrap_or_else(|| "icon-1024.png".into());
    const N: u32 = 1024;
    let mut buf = vec![0u8; (N * N * 4) as usize];
    let c = N as f32 / 2.0;
    for y in 0..N {
        for x in 0..N {
            let (fx, fy) = (x as f32 + 0.5 - c, y as f32 + 0.5 - c);
            // macOS-style tile: ~80% of the canvas, big corner radius
            let tile = rounded_box(fx, fy, 410.0, 185.0);
            let tile_a = 1.0 - smooth(-1.0, 1.0, tile);
            // diagonal gradient, teal -> deep indigo
            let g = ((fx + fy) / (2.0 * 410.0) * 0.5 + 0.5).clamp(0.0, 1.0);
            let (r, gr, b) = (30.0 + (88.0 - 30.0) * g, 200.0 + (60.0 - 200.0) * g, 190.0);
            let (mut rr, mut gg, mut bb) = (r, gr, b);

            // magnifier: ring + handle, in white
            let (cx, cy, radius, w) = (-70.0f32, -70.0f32, 170.0f32, 56.0f32);
            let ring = ((fx - cx).hypot(fy - cy) - radius).abs() - w / 2.0;
            let start = (radius + 14.0) * std::f32::consts::FRAC_1_SQRT_2;
            let (ax, ay, bx, by) = (cx + start, cy + start, 250.0f32, 250.0f32);
            let (dx, dy) = (bx - ax, by - ay);
            let t = (((fx - ax) * dx + (fy - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
            let handle = (fx - (ax + t * dx)).hypot(fy - (ay + t * dy)) - 36.0;
            let glyph = 1.0 - smooth(-1.0, 1.0, ring.min(handle));
            rr += (255.0 - rr) * glyph;
            gg += (255.0 - gg) * glyph;
            bb += (255.0 - bb) * glyph;

            let i = ((y * N + x) * 4) as usize;
            buf[i] = rr as u8;
            buf[i + 1] = gg as u8;
            buf[i + 2] = bb as u8;
            buf[i + 3] = (tile_a * 255.0) as u8;
        }
    }
    let mut enc = png::Encoder::new(
        BufWriter::new(File::create(&out).expect("create png")),
        N,
        N,
    );
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .expect("header")
        .write_image_data(&buf)
        .expect("pixels");
    println!("wrote {out}");
}
