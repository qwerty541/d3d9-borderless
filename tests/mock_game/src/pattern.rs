//! A picture that is difficult to enlarge: noise, thin lines, circles and a gradient. The renderer shows
//! it, and the observer knows what it has to look like on the monitor.

/// Red, green and blue of a pixel in a picture of this size
pub fn color(x: i32, y: i32, (width, height): (i32, i32)) -> [u8; 3] {
    match x * 4 / width {
        0 => noise(x, y),
        1 if (x + y * 2) % 11 < 3 => [255, 255, 255],
        1 => [0, 0, 0],
        2 => {
            let (dx, dy) = (x - width * 5 / 8, y - height / 2);
            let radius = ((dx * dx + dy * dy) as f32).sqrt() as i32;
            if radius % 7 < 2 {
                [230, 77, 26]
            } else {
                [26, 51, 102]
            }
        }
        _ => {
            let [across, down] = [x * 255 / width, y * 255 / height].map(|v| v as u8);
            [across, down, 255 - down]
        }
    }
}

fn noise(x: i32, y: i32) -> [u8; 3] {
    let mut bits = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca77);
    bits = (bits ^ (bits >> 15)).wrapping_mul(0xc2b2_ae3d);
    bits ^= bits >> 13;
    [bits, bits >> 8, bits >> 16].map(|bits| bits as u8)
}
