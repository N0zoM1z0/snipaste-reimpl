//! The pixel container: premultiplied 8-bit RGBA or BGRA, rows packed.

use sp_core::{Rect, Rgba};

/// Channel order in memory. Effects work on either; codecs and the
/// platform layer convert where needed (Windows bitmaps are BGRA).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Rgba,
    Bgra,
}

/// A premultiplied-alpha image.
#[derive(Clone, PartialEq, Eq)]
pub struct Image {
    width: u32,
    height: u32,
    order: Order,
    data: Vec<u8>,
}

impl std::fmt::Debug for Image {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Image({}x{} {:?})", self.width, self.height, self.order)
    }
}

impl Image {
    /// A transparent image.
    pub fn new(width: u32, height: u32, order: Order) -> Self {
        Self { width, height, order, data: vec![0; width as usize * height as usize * 4] }
    }

    pub fn filled(width: u32, height: u32, order: Order, color: Rgba) -> Self {
        let px = premultiply(color, order);
        let mut data = Vec::with_capacity(width as usize * height as usize * 4);
        for _ in 0..width as usize * height as usize {
            data.extend_from_slice(&px);
        }
        Self { width, height, order, data }
    }

    /// Wraps premultiplied pixel data (length must be `width * height * 4`).
    pub fn from_raw(width: u32, height: u32, order: Order, data: Vec<u8>) -> Option<Self> {
        (data.len() == width as usize * height as usize * 4).then_some(Self { width, height, order, data })
    }

    /// From straight-alpha RGBA bytes.
    pub fn from_straight_rgba(width: u32, height: u32, mut data: Vec<u8>) -> Option<Self> {
        if data.len() != width as usize * height as usize * 4 {
            return None;
        }
        for px in data.chunks_exact_mut(4) {
            let a = u32::from(px[3]);
            if a != 255 {
                for c in &mut px[..3] {
                    *c = mul_div255(u32::from(*c), a) as u8;
                }
            }
        }
        Some(Self { width, height, order: Order::Rgba, data })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn order(&self) -> Order {
        self.order
    }

    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.width as i32, self.height as i32)
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }

    pub fn data_mut(&mut self) -> &mut [u8] {
        &mut self.data
    }

    pub fn into_raw(self) -> Vec<u8> {
        self.data
    }

    pub fn stride(&self) -> usize {
        self.width as usize * 4
    }

    pub fn row(&self, y: u32) -> &[u8] {
        let s = self.stride();
        &self.data[y as usize * s..(y as usize + 1) * s]
    }

    pub fn row_mut(&mut self, y: u32) -> &mut [u8] {
        let s = self.stride();
        &mut self.data[y as usize * s..(y as usize + 1) * s]
    }

    /// Premultiplied pixel in this image's channel order.
    pub fn pixel_raw(&self, x: u32, y: u32) -> [u8; 4] {
        let i = (y as usize * self.width as usize + x as usize) * 4;
        self.data[i..i + 4].try_into().unwrap()
    }

    /// Straight-alpha color of a pixel.
    pub fn pixel(&self, x: u32, y: u32) -> Rgba {
        unpremultiply(self.pixel_raw(x, y), self.order)
    }

    pub fn set_pixel(&mut self, x: u32, y: u32, c: Rgba) {
        let i = (y as usize * self.width as usize + x as usize) * 4;
        let px = premultiply(c, self.order);
        self.data[i..i + 4].copy_from_slice(&px);
    }

    /// Converts to another channel order in place (swaps R and B).
    pub fn convert(&mut self, order: Order) {
        if self.order != order {
            for px in self.data.chunks_exact_mut(4) {
                px.swap(0, 2);
            }
            self.order = order;
        }
    }

    pub fn converted(mut self, order: Order) -> Self {
        self.convert(order);
        self
    }

    /// Copies a rectangle (clipped to the image) into a new image.
    pub fn crop(&self, r: Rect) -> Image {
        let Some(r) = r.intersect(self.bounds()) else {
            return Image::new(0, 0, self.order);
        };
        let mut out = Image::new(r.width as u32, r.height as u32, self.order);
        let w = r.width as usize * 4;
        for y in 0..r.height {
            let src = &self.row((r.y + y) as u32)[r.x as usize * 4..r.x as usize * 4 + w];
            out.row_mut(y as u32).copy_from_slice(src);
        }
        out
    }

    /// Copies `src` into this image with its top-left at (x, y), clipped.
    pub fn paste(&mut self, src: &Image, x: i32, y: i32) {
        debug_assert_eq!(src.order, self.order);
        let Some(r) = Rect::new(x, y, src.width as i32, src.height as i32).intersect(self.bounds()) else {
            return;
        };
        let w = r.width as usize * 4;
        for row in r.y..r.bottom() {
            let sx = (r.x - x) as usize * 4;
            let s = &src.row((row - y) as u32)[sx..sx + w];
            let dx = r.x as usize * 4;
            self.row_mut(row as u32)[dx..dx + w].copy_from_slice(s);
        }
    }

    /// True when every pixel is fully opaque.
    pub fn is_opaque(&self) -> bool {
        self.data.chunks_exact(4).all(|p| p[3] == 255)
    }

    /// Straight-alpha RGBA bytes (for encoders).
    pub fn to_straight_rgba(&self) -> Vec<u8> {
        let mut out = self.data.clone();
        for px in out.chunks_exact_mut(4) {
            if self.order == Order::Bgra {
                px.swap(0, 2);
            }
            let a = u32::from(px[3]);
            if a != 0 && a != 255 {
                for c in &mut px[..3] {
                    *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
        out
    }
}

/// `x * a / 255`, rounded.
#[inline]
pub fn mul_div255(x: u32, a: u32) -> u32 {
    let t = x * a + 128;
    (t + (t >> 8)) >> 8
}

pub fn premultiply(c: Rgba, order: Order) -> [u8; 4] {
    let a = u32::from(c.a);
    let (r, g, b) = (mul_div255(c.r.into(), a) as u8, mul_div255(c.g.into(), a) as u8, mul_div255(c.b.into(), a) as u8);
    match order {
        Order::Rgba => [r, g, b, c.a],
        Order::Bgra => [b, g, r, c.a],
    }
}

pub fn unpremultiply(px: [u8; 4], order: Order) -> Rgba {
    let (r, g, b) = match order {
        Order::Rgba => (px[0], px[1], px[2]),
        Order::Bgra => (px[2], px[1], px[0]),
    };
    let a = u32::from(px[3]);
    if a == 0 {
        return Rgba::TRANSPARENT;
    }
    let un = |c: u8| ((u32::from(c) * 255 + a / 2) / a).min(255) as u8;
    Rgba::rgba(un(r), un(g), un(b), px[3])
}
