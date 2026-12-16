//! Rebuild with rustc packaging/icon.rs -o target/icon.exe, then run target/icon.exe.
use std::io::{self, Write};

fn color(x: f32, y: f32) -> Option<[u8; 3]> {
    let dx = ((x - 16.).abs() - 9.).max(0.);
    let dy = ((y - 16.).abs() - 9.).max(0.);
    if dx * dx + dy * dy > 49. {
        return None;
    }
    // Lean the F forward. Cut both terminals at the same angle so the
    // silhouette stays legible on the 16-pixel notification icon.
    let u = x + 0.18 * (y - 16.);
    let stem = (8.5..13.7).contains(&u) && (6.5..25.5).contains(&y);
    let upper = (6.5..11.).contains(&y) && u >= 8.5 && u < 24.2 - 0.38 * (y - 6.5);
    let mid = (14.3..18.6).contains(&y) && u >= 8.5 && u < 21.7 - 0.38 * (y - 14.3);
    if stem || upper || mid {
        return Some([255; 3]);
    }
    let t = (x * 0.34 + y * 0.66) / 32.;
    Some([
        (255. - 38. * t) as u8,
        (88. - 63. * t) as u8,
        (155. - 67. * t) as u8,
    ])
}
fn bitmap(side: u32) -> Vec<u8> {
    let mask_size = side.div_ceil(32) * 4 * side;
    let mut bytes = Vec::new();
    for v in [40, side, side * 2, 0x200001, 0, side * side * 4, 0, 0, 0, 0] {
        bytes.extend(v.to_le_bytes());
    }
    for y in (0..side).rev() {
        for x in 0..side {
            let mut channels = [0u32; 3];
            let mut count = 0;
            for j in 0..4 {
                for i in 0..4 {
                    let scaled =
                        |v: u32, k: u32| (v as f32 + (k as f32 + 0.5) / 4.) * 32. / side as f32;
                    if let Some(rgb) = color(scaled(x, i), scaled(y, j)) {
                        count += 1;
                        for c in 0..3 {
                            channels[c] += rgb[c] as u32
                        }
                    }
                }
            }
            bytes.extend(channels.map(|c| (c / count.max(1)) as u8));
            bytes.push((count * 255 / 16) as u8);
        }
    }
    bytes.resize(bytes.len() + mask_size as usize, 0);
    bytes
}
fn main() -> io::Result<()> {
    let sizes = [16, 20, 24, 32, 48, 64, 128, 256];
    let mut out = std::fs::File::create("packaging/FastestMon.ico")?;
    out.write_all(&[0, 0, 1, 0, sizes.len() as u8, 0])?;
    let mut payload = Vec::new();
    for n in sizes {
        let data = bitmap(n);
        out.write_all(&[n as u8, n as u8, 0, 0, 1, 0, 32, 0])?;
        out.write_all(&(data.len() as u32).to_le_bytes())?;
        out.write_all(&((6 + 16 * sizes.len() + payload.len()) as u32).to_le_bytes())?;
        payload.extend(data);
    }
    out.write_all(&payload)
}
