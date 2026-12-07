//! The collapsing panel: the whole
//! panel shrinks to 0.3 of its size and fades, with the desktop around it.
//!
//! The software renderer cannot scale elements, so the panel is drawn once
//! into a picture by Slint itself (`take_snapshot` of the widget's own
//! window) and this module scales that picture for each frame. `AppWindow`
//! shows it instead of the panel while `folding` is set; the rest of the
//! window is transparent. Neither window is resized or moved meanwhile.

use crate::AppWindow;
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};
use std::cell::{OnceCell, RefCell};

/// Size of the panel when fully collapsed.
const SMALL: f32 = 0.3;

/// Premultiplied pixels with a transparent border of one pixel, so the
/// scaled picture has soft edges.
struct Level {
    stride: usize,
    /// Size without the border.
    width: usize,
    height: usize,
    px: Vec<u32>,
}

impl Level {
    fn new(width: usize, height: usize) -> Level {
        let stride = width + 2;
        Level {
            stride,
            width,
            height,
            px: vec![0; stride * (height + 2)],
        }
    }

    fn at(&self, x: usize, y: usize) -> u32 {
        self.px[(y + 1) * self.stride + x + 1]
    }

    fn set(&mut self, x: usize, y: usize, v: u32) {
        let i = (y + 1) * self.stride + x + 1;
        self.px[i] = v;
    }

    /// Half the size, each pixel the average of four.
    fn half(&self) -> Level {
        let mut l = Level::new(self.width.div_ceil(2), self.height.div_ceil(2));
        for y in 0..l.height {
            for x in 0..l.width {
                // Past an odd edge: the transparent border.
                let (a, b) = (2 * x, 2 * y);
                let four = [
                    self.at(a, b),
                    self.at(a + 1, b),
                    self.at(a, b + 1),
                    self.at(a + 1, b + 1),
                ];
                let sum = |shift: u32| four.iter().map(|p| p >> shift & 0xff).sum::<u32>();
                let v = (0..4).fold(0, |v, c| v | (sum(c * 8) + 2) / 4 << (c * 8));
                l.set(x, y, v);
            }
        }
        l
    }
}

/// The panel at full size, and where it shrinks to.
pub struct Picture {
    full: Level,
    /// Made when it is first needed, some frames in.
    half: OnceCell<Level>,
    /// The point that stays in place, in pixels of the picture.
    origin: (f32, f32),
}

/// `a` to `b` by `f` (0–256), all four channels.
fn mix(a: u32, b: u32, f: u32) -> u32 {
    const M: u32 = 0x00ff_00ff;
    let g = 256 - f;
    let lo = ((a & M) * g + (b & M) * f) >> 8 & M;
    let hi = ((a >> 8 & M) * g + (b >> 8 & M) * f) & !M;
    lo | hi
}

/// For each target pixel of `n`: the source pixel before it (border
/// included) and how far it is to the next (0–256). Only the pixels the
/// scaled picture covers: `(first, list)`.
fn steps(n: usize, level: usize, shrink: f32, origin: f32, scale: f32) -> (usize, Vec<(usize, u32)>) {
    let mut first = 0;
    let mut list = Vec::with_capacity(n);
    for i in 0..n {
        let full = (i as f32 + 0.5 - origin) / scale + origin;
        let u = full / shrink + 0.5;
        if u < 0.0 || u >= level as f32 + 1.0 {
            continue;
        }
        if list.is_empty() {
            first = i;
        }
        list.push((u as usize, (u.fract() * 256.0) as u32));
    }
    (first, list)
}

impl Picture {
    pub fn new(shot: &SharedPixelBuffer<Rgba8Pixel>, origin: (f32, f32)) -> Picture {
        let (w, h) = (shot.width() as usize, shot.height() as usize);
        let mut full = Level::new(w, h);
        let stride = full.stride;
        for (line, to) in shot.as_slice().chunks_exact(w.max(1)).zip(full.px.chunks_exact_mut(stride).skip(1)) {
            for (p, to) in line.iter().zip(&mut to[1..]) {
                *to = if p.a == 255 {
                    u32::from_le_bytes([p.r, p.g, p.b, 255])
                } else {
                    let a = p.a as u32;
                    let pm = |c: u8| (c as u32 * a + 127) / 255;
                    pm(p.r) | pm(p.g) << 8 | pm(p.b) << 16 | a << 24
                };
            }
        }
        debug_assert_eq!(full.height, h);
        Picture { full, half: OnceCell::new(), origin }
    }

    /// The panel scaled by `scale` about the origin, in a buffer of the
    /// window's size (premultiplied).
    pub fn scaled(&self, scale: f32) -> SharedPixelBuffer<Rgba8Pixel> {
        let (w, h) = (self.full.width, self.full.height);
        let (level, shrink) = if scale > 0.5 {
            (&self.full, 1.0)
        } else {
            (self.half.get_or_init(|| self.full.half()), 2.0)
        };
        let (left, cols) = steps(w, level.width, shrink, self.origin.0, scale);
        let (top, rows) = steps(h, level.height, shrink, self.origin.1, scale);
        let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(w as u32, h as u32);
        let px = out.make_mut_slice();
        for (r, &(sy, fy)) in rows.iter().enumerate() {
            let upper = &level.px[sy * level.stride..][..level.stride];
            let lower = &level.px[(sy + 1) * level.stride..][..level.stride];
            let line = &mut px[(top + r) * w + left..][..cols.len()];
            for (d, &(sx, fx)) in line.iter_mut().zip(&cols) {
                let a = mix(upper[sx], upper[sx + 1], fx);
                let b = mix(lower[sx], lower[sx + 1], fx);
                let [r, g, b, a] = mix(a, b, fy).to_le_bytes();
                *d = Rgba8Pixel { r, g, b, a };
            }
        }
        out
    }
}

thread_local! {
    static PICTURE: RefCell<Option<Picture>> = const { RefCell::new(None) };
    /// Taken ahead (`prepare`), for the next `start`.
    static READY: RefCell<Option<Picture>> = const { RefCell::new(None) };
}

/// Connects the window's `fold-frame`. Call once.
pub fn wire(ui: &AppWindow) {
    ui.on_fold_frame(|g| {
        PICTURE.with(|p| match &*p.borrow() {
            Some(p) => Image::from_rgba8_premultiplied(p.scaled(SMALL + (1.0 - SMALL) * g)),
            None => Image::default(),
        })
    });
}

/// The panel as it is now.
fn shoot(ui: &AppWindow) -> Option<Picture> {
    ui.set_folding(false);
    let shot = ui.window().take_snapshot().ok()?;
    Some(Picture::new(&shot, (0.0, 0.0)))
}

/// Takes the picture of the hidden panel ahead of `start`.
pub fn prepare(ui: &AppWindow) {
    let picture = shoot(ui);
    ui.set_folding(true);
    READY.with(|r| *r.borrow_mut() = picture);
}

/// Frees a picture from `prepare` that was not used.
pub fn unprepare() {
    READY.with(|r| *r.borrow_mut() = None);
}

/// Shows the panel's picture in its place: the one from `prepare`, or the
/// panel as it is now.
/// `origin`: the point it shrinks into, in physical pixels of the window.
/// False if there is no picture: the panel itself stays.
pub fn start(ui: &AppWindow, origin: (f32, f32)) -> bool {
    let size = ui.window().size();
    let ready = READY
        .with(|r| r.borrow_mut().take())
        // Another monitor's scale may have changed the window.
        .filter(|p| (p.full.width, p.full.height) == (size.width as usize, size.height as usize));
    let Some(mut picture) = ready.or_else(|| shoot(ui)) else {
        return false;
    };
    picture.origin = origin;
    PICTURE.with(|p| *p.borrow_mut() = Some(picture));
    ui.set_folding(true);
    true
}

/// Frees the picture.
pub fn clear() {
    PICTURE.with(|p| *p.borrow_mut() = None);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(w: u32, h: u32) -> SharedPixelBuffer<Rgba8Pixel> {
        let mut b = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
        for (i, p) in b.make_mut_slice().iter_mut().enumerate() {
            *p = Rgba8Pixel { r: (i % 251) as u8, g: 100, b: 200, a: 255 };
        }
        b
    }

    #[test]
    fn full_size_is_the_panel_itself() {
        let b = square(37, 21);
        let p = Picture::new(&b, (37.0, 0.0));
        assert_eq!(p.scaled(1.0).as_slice(), b.as_slice());
    }

    #[test]
    fn shrinks_into_the_top_right_corner() {
        let b = square(100, 200);
        let out = Picture::new(&b, (100.0, 0.0)).scaled(0.3);
        let at = |x: usize, y: usize| out.as_slice()[y * 100 + x].a;
        // 30 × 60 pixels, at the right, at the top.
        assert_eq!((at(99, 0), at(71, 58)), (255, 255));
        assert_eq!((at(68, 0), at(99, 61), at(0, 0), at(0, 199)), (0, 0, 0, 0));
    }

    #[test]
    fn shrinks_into_the_bottom_left_corner() {
        let out = Picture::new(&square(100, 200), (0.0, 200.0)).scaled(0.3);
        let at = |x: usize, y: usize| out.as_slice()[y * 100 + x].a;
        // 30 × 60 pixels, at the left, at the bottom.
        assert_eq!((at(0, 199), at(28, 141)), (255, 255));
        assert_eq!((at(31, 199), at(0, 138), at(99, 199), at(0, 0)), (0, 0, 0, 0));
    }

    #[test]
    fn shrinks_into_the_pill_when_the_panel_had_to_move() {
        // The pill is 150 px down the panel's right edge.
        let out = Picture::new(&square(100, 200), (100.0, 150.0)).scaled(0.4);
        let at = |x: usize, y: usize| out.as_slice()[y * 100 + x].a;
        // 80 px high, from 90 (= 150 × 0.6).
        assert_eq!((at(80, 91), at(80, 168)), (255, 255));
        assert_eq!((at(80, 88), at(80, 171)), (0, 0));
    }
}
