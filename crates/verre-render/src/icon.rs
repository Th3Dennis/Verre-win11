const TOP: [f32; 3] = [118.0, 176.0, 255.0];
const BOTTOM: [f32; 3] = [52.0, 104.0, 226.0];
const MARK: [(f32, f32); 3] = [(0.30, 0.32), (0.50, 0.70), (0.70, 0.32)];

fn coverage(distance: f32) -> f32 {
    (0.5 - distance).clamp(0.0, 1.0)
}

fn rounded_rect_distance(x: f32, y: f32, size: f32, radius: f32) -> f32 {
    let half = size / 2.0;
    let qx = (x - half).abs() - (half - radius);
    let qy = (y - half).abs() - (half - radius);
    let outside = qx.max(0.0).hypot(qy.max(0.0));
    outside + qx.max(qy).min(0.0) - radius
}

fn segment_distance(px: f32, py: f32, (ax, ay): (f32, f32), (bx, by): (f32, f32)) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let t = (((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (px - ax - t * dx).hypot(py - ay - t * dy)
}

// Rounded glass tile with a white V, as straight alpha RGBA
pub fn logo_rgba(size: u32) -> Vec<u8> {
    let s = size as f32;
    let stroke = s * 0.065;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let alpha = coverage(rounded_rect_distance(px, py, s, s * 0.24));
            let (u, v) = (px / s, py / s);
            let mark_distance = segment_distance(u, v, MARK[0], MARK[1])
                .min(segment_distance(u, v, MARK[1], MARK[2]))
                * s;
            let mark = coverage(mark_distance - stroke);
            for (top, bottom) in TOP.iter().zip(BOTTOM) {
                let base = top + (bottom - top) * v;
                out.push((base + (255.0 - base) * mark).round() as u8);
            }
            out.push((alpha * 255.0).round() as u8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(rgba: &[u8], size: u32, x: u32, y: u32) -> &[u8] {
        let i = ((y * size + x) * 4) as usize;
        &rgba[i..i + 4]
    }

    #[test]
    fn logo_has_transparent_corners_and_white_mark() {
        let size = 32;
        let rgba = logo_rgba(size);
        assert_eq!(rgba.len(), (size * size * 4) as usize);
        assert_eq!(pixel(&rgba, size, 0, 0)[3], 0);
        assert_eq!(pixel(&rgba, size, size / 2, 2)[3], 255);
        assert_eq!(pixel(&rgba, size, 16, 22), [255, 255, 255, 255]);
    }
}
