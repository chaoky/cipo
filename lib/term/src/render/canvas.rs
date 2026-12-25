use super::Rgb;

/// Bytes: red, green, blue and an alpha that is always full.
pub(super) const PIXEL: usize = 4;

/// One row's pixels, with the drawing limited to its edges.
pub(super) struct Canvas<'a> {
    pixels: &'a mut [u8],
    width: usize,
    height: usize,
}

impl<'a> Canvas<'a> {
    pub(super) fn new(pixels: &'a mut [u8], height: usize) -> Self {
        let width = pixels.len() / PIXEL / height;
        Self {
            pixels,
            width,
            height,
        }
    }

    pub(super) fn clear(&mut self, [r, g, b]: Rgb) {
        self.pixels.as_chunks_mut::<PIXEL>().0.fill([r, g, b, 255]);
    }

    pub(super) fn fill(&mut self, area: Area, color: Rgb) {
        let right = (area.x + area.width).min(self.width);
        for y in area.y..(area.y + area.height).min(self.height) {
            for x in area.x..right {
                self.set(x, y, color);
            }
        }
    }

    pub(super) fn blend(&mut self, x: i32, y: i32, color: Rgb, alpha: u8) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let (x, y) = (x as usize, y as usize);
        self.set(x, y, mix(self.get(x, y), color, alpha));
    }

    fn get(&self, x: usize, y: usize) -> Rgb {
        let at = (y * self.width + x) * PIXEL;
        [self.pixels[at], self.pixels[at + 1], self.pixels[at + 2]]
    }

    fn set(&mut self, x: usize, y: usize, color: Rgb) {
        let at = (y * self.width + x) * PIXEL;
        self.pixels[at..at + 3].copy_from_slice(&color);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Area {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

impl Area {
    pub(super) fn left(self, width: usize) -> Self {
        Self { width, ..self }
    }

    pub(super) fn right(self, width: usize) -> Self {
        Self {
            x: self.x + self.width - width,
            width,
            ..self
        }
    }

    pub(super) fn top(self, height: usize) -> Self {
        Self { height, ..self }
    }

    pub(super) fn bottom(self, height: usize) -> Self {
        Self {
            y: self.y + self.height - height,
            height,
            ..self
        }
    }
}

pub(super) fn mix(under: Rgb, over: Rgb, alpha: u8) -> Rgb {
    let alpha = alpha as u32;
    std::array::from_fn(|i| {
        ((under[i] as u32 * (255 - alpha) + over[i] as u32 * alpha) / 255) as u8
    })
}
