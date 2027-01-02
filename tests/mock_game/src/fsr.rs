//! What FSR 1 makes of a picture, calculated without a graphics card. The DLL has the same as shaders, in
//! `src/shaders/fsr.hlsl`. This here is closer to the original, `ffx_fsr1.h` by AMD, and has the same
//! license, see `src/shaders/LICENSE-FSR`.

/// From 0 to 1
type Color = [f32; 3];

pub struct Picture {
    size: (i32, i32),
    pixels: Vec<Color>,
}

/// How far up, left, right and down the neighbors are
const NEIGHBORS: [(i32, i32); 4] = [(0, -1), (-1, 0), (1, 0), (0, 1)];

/// The closest pixels to a point between them
const SQUARE: [(i32, i32); 4] = [(0, 0), (1, 0), (0, 1), (1, 1)];

/// The pixels that one of the enlarged picture is made of
const AROUND: [(i32, i32); 12] = [
    (0, -1),
    (1, -1),
    (-1, 0),
    (0, 0),
    (1, 0),
    (2, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
    (2, 1),
    (0, 2),
    (1, 2),
];

fn mix(a: Color, b: Color, f: impl Fn(f32, f32) -> f32) -> Color {
    [f(a[0], b[0]), f(a[1], b[1]), f(a[2], b[2])]
}

fn darkest(colors: [Color; 4]) -> Color {
    colors
        .into_iter()
        .fold([1.0; 3], |a, b| mix(a, b, f32::min))
}

fn brightest(colors: [Color; 4]) -> Color {
    colors
        .into_iter()
        .fold([0.0; 3], |a, b| mix(a, b, f32::max))
}

impl Picture {
    /// With eight bits for each color, as in a render target
    pub fn new(size: (i32, i32), color: impl Fn(i32, i32) -> [u8; 3]) -> Self {
        Self::with(size, |x, y| color(x, y).map(|v| f32::from(v) / 255.0))
    }

    fn with(size: (i32, i32), color: impl Fn(i32, i32) -> Color) -> Self {
        let places = (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y)));
        let pixels = places.map(|(x, y)| color(x, y)).collect();
        Self { size, pixels }
    }

    fn at(&self, x: i32, y: i32) -> Color {
        let (x, y) = (x.clamp(0, self.size.0 - 1), y.clamp(0, self.size.1 - 1));
        self.pixels[(y * self.size.0 + x) as usize]
    }

    /// The colors of a pixel, from 0 to 255
    pub fn color(&self, x: i32, y: i32) -> [u8; 3] {
        self.at(x, y).map(|v| (v * 255.0).round() as u8)
    }

    /// Edge adaptive spatial upsampling
    pub fn enlarge(&self, size: (i32, i32)) -> Self {
        let exact = |v: i32, from: i32, to: i32| (v as f32 + 0.5) * from as f32 / to as f32 - 0.5;
        Self::new(size, |x, y| {
            let x = exact(x, self.size.0, size.0);
            let y = exact(y, self.size.1, size.1);
            let first = (x.floor() as i32, y.floor() as i32);
            let color = self.between(first, (x - x.floor(), y - y.floor()));
            color.map(|v| (v * 255.0).round() as u8)
        })
    }

    /// The color at a point that is `part` of a pixel away from the middle of the `first` one
    fn between(&self, first: (i32, i32), part: (f32, f32)) -> Color {
        let at = |x: i32, y: i32| self.at(first.0 + x, first.1 + y);
        let luma = |x, y| {
            let [red, green, blue] = at(x, y);
            red / 2.0 + green + blue / 2.0
        };

        // Where the picture gets brighter, and how much of an edge that is
        let (mut direction, mut edge) = ((0.0, 0.0), 0.0);
        for (x, y) in SQUARE {
            let close = |is_second, part: f32| if is_second { part } else { 1.0 - part };
            let share = close(x == 1, part.0) * close(y == 1, part.1);
            let middle = luma(x, y);
            let [above, left, right, below] = NEIGHBORS.map(|(dx, dy)| luma(x + dx, y + dy));
            for (sum, before, after) in [
                (&mut direction.0, left, right),
                (&mut direction.1, above, below),
            ] {
                *sum += (after - before) * share;
                let steepest = (after - middle).abs().max((middle - before).abs());
                let even = ((after - before).abs() / steepest.max(1e-6)).min(1.0);
                edge += even * even * share;
            }
        }
        let length = direction.0.hypot(direction.1);
        let (dx, dy) = if length * length < 1.0 / 32768.0 {
            (1.0, 0.0)
        } else {
            (direction.0 / length, direction.1 / length)
        };
        let edge = (edge / 2.0) * (edge / 2.0);

        // Lanczos, more or less, along the edge
        let stretch = 1.0 / f32::max(dx.abs(), dy.abs());
        let shape = (1.0 + (stretch - 1.0) * edge, 1.0 - 0.5 * edge);
        let lobe = 0.5 + (0.25 - 0.04 - 0.5) * edge;
        let (mut sum, mut weight) = ([0.0; 3], 0.0);
        for (x, y) in AROUND {
            let (ox, oy) = (x as f32 - part.0, y as f32 - part.1);
            let along = ((ox * dx + oy * dy) * shape.0, (oy * dx - ox * dy) * shape.1);
            let distance = (along.0 * along.0 + along.1 * along.1).min(1.0 / lobe);
            let base = (2.0 / 5.0 * distance - 1.0).powi(2);
            let window = (lobe * distance - 1.0).powi(2);
            let w = (25.0 / 16.0 * base - 9.0 / 16.0) * window;
            sum = mix(sum, at(x, y), |sum, color| sum + color * w);
            weight += w;
        }
        let closest = SQUARE.map(|(x, y)| at(x, y));
        let color = mix(sum.map(|v| v / weight), darkest(closest), f32::max);
        mix(color, brightest(closest), f32::min)
    }

    /// Robust contrast adaptive sharpening
    pub fn sharpen(&self) -> Self {
        Self::with(self.size, |x, y| {
            let around = NEIGHBORS.map(|(dx, dy)| self.at(x + dx, y + dy));
            let here = self.at(x, y);
            let (low, high) = (darkest(around), brightest(around));
            // So much can be taken from the neighbors before something gets darker than black or brighter
            // than white
            let limits = [0, 1, 2].map(|i| {
                let until_black = low[i].min(here[i]) / (4.0 * high[i]).max(1e-6);
                let until_white = (1.0 - high[i].max(here[i])) / (4.0 - 4.0 * low[i]).max(1e-6);
                until_black.min(until_white)
            });
            let limit = limits.into_iter().fold(3.0 / 16.0, f32::min) * 2f32.powf(-0.2);
            let sum = around
                .into_iter()
                .fold([0.0; 3], |a, b| mix(a, b, |a, b| a + b));
            mix(here, sum, |here, sum| {
                (here - limit * sum) / (1.0 - 4.0 * limit)
            })
        })
    }
}
