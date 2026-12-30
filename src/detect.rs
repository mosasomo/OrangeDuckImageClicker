//! Finds the round orange PUMP button in a BGRA frame by colour and shape.
//! Works at any button size and needs no template image.

use crate::{image::Image, settings::Settings, template::{Match, Template}};
use std::path::Path;

/// Only every STEP-th pixel in each direction is checked in the first pass.
const STEP: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Button {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// The rules from settings.txt, prepared for quick checks.
#[derive(Clone)]
struct Rules {
    /// Bit position of the button colour's strongest, middle and weakest channel.
    hi: u32,
    mid: u32,
    lo: u32,
    lo_range: (i32, i32),
    mid_base: i32,
    slope: i32,
    tolerance: i32,
    min_bright: i32,
    dark: u32,
    min_size: usize,
    max_size: usize,
    round: usize,
    fill: u32,
    icon: (u32, u32),
    corners: u32,
}

impl Rules {
    /// The game mixes white into the button, e.g. (255,138,43) becomes (255,159,82). That
    /// raises the middle and weakest channel together, so the weakest tells how much white
    /// there is, and the middle one must match it. Everything is relative to the strongest
    /// channel (in 1/1000), which also allows a darkened button.
    fn new(s: &Settings) -> Self {
        let c = s.button_color.0;
        let mut order = [(c[0], 16), (c[1], 8), (c[2], 0)];
        order.sort_by(|a, b| b.0.cmp(&a.0));
        let [(h, hi), (m, mid), (l, lo)] = order;
        let part = |v: u32| (v * 1000 / h.max(1)) as i32;
        let (m, l, tolerance) = (part(m), part(l), s.color_tolerance.min(100) as i32 * 10);
        let slope = (1000 - m) * 1000 / (1000 - l).max(1);
        Rules {
            hi, mid, lo, slope, tolerance,
            lo_range: (l - tolerance, l + (1000 - l) * s.max_white.min(100) as i32 / 100 + if s.max_white == 0 { tolerance } else { 0 }),
            mid_base: m - slope * l / 1000,
            min_bright: s.min_brightness.min(255) as i32,
            dark: s.icon_darkness,
            min_size: s.min_size as usize,
            max_size: s.max_size as usize,
            round: s.min_roundness as usize,
            fill: s.min_fill,
            icon: (s.min_icon, s.max_icon),
            corners: s.max_corners,
        }
    }

    /// Has the button's colour.
    #[inline(always)]
    fn is_orange(&self, p: u32) -> bool {
        let ch = |shift: u32| ((p >> shift) & 255) as i32;
        let (h, m, l) = (ch(self.hi), ch(self.mid), ch(self.lo));
        h >= self.min_bright
            && l * 1000 >= h * self.lo_range.0
            && l * 1000 <= h * self.lo_range.1
            && (m * 1000 - h * self.mid_base - l * self.slope).abs() <= h * self.tolerance
    }

    /// The hand icon and the PUMP text.
    #[inline(always)]
    fn is_dark(&self, p: u32) -> bool {
        (p >> 16) & 255 < self.dark && (p >> 8) & 255 < self.dark && p & 255 < self.dark
    }
}

pub struct Detector {
    /// The user's own picture. Err: it is set but cannot be used, so nothing is found.
    template: Option<Result<Template, ()>>,
    source: (usize, usize),
    pixel: crate::settings::Pixel,
    min_score: f32,
    /// The last best match of the picture, even if it was too weak.
    pub best: Option<Match>,
    rules: Rules,
    grid: Vec<bool>,
    stack: Vec<usize>,
}

impl Detector {
    pub fn new(s: &Settings) -> Self {
        Detector { template: None, source: (0,0), pixel: s.click_pixel, min_score: s.image_match as f32 / 100.0, best: None, rules: Rules::new(s), grid: Vec::new(), stack: Vec::new() }
    }

    /// Also loads the picture, if one is set. Returns what is wrong with it, if anything.
    pub fn load(s: &Settings, folder: &Path) -> (Self, Option<String>) {
        let mut d = Self::new(s);
        if s.image.eq_ignore_ascii_case("none") { return (d, None); }
        let made = Image::load(&folder.join(&s.image)).ok_or(format!("Could not open the image \"{}\".", s.image))
            .and_then(|i| { d.source = (i.w,i.h); Template::new(&i, s.image_round, s.image_size_range) });
        let problem = made.as_ref().err().cloned();
        d.template = Some(made.map_err(|_| ()));
        (d, problem)
    }

    /// Keep the outline centred on the match, independently of the press point.
    pub fn target(&self, b: Button) -> Button {
        if !self.uses_image() || self.pixel.0.is_none() { return b; }
        let (x,y) = self.pixel.scaled(self.source, (b.w as usize,b.h as usize));
        Button { x: b.x - b.w/2 + x as i32, y: b.y - b.h/2 + y as i32, ..b }
    }

    pub fn uses_image(&self) -> bool { self.template.is_some() }

    pub fn find(&mut self, px: &[u32], w: usize, h: usize) -> Option<Button> {
        if let Some(t) = &mut self.template {
            self.best = t.as_mut().ok()?.find(px, w, h);
            return self.best.filter(|m| m.score >= self.min_score)
                .map(|m| Button { x: (m.x + m.w / 2) as i32, y: (m.y + m.h / 2) as i32, w: m.w as i32, h: m.h as i32 });
        }
        self.scan(px, w, h, |_, _| {})
    }

    /// Same as find, and also passes every orange area with the verdict to `report`.
    pub fn scan(&mut self, px: &[u32], w: usize, h: usize, mut report: impl FnMut([usize; 4], &Result<(), String>)) -> Option<Button> {
        let rules = self.rules.clone();
        let (gw, gh) = (w / STEP, h / STEP);
        self.grid.clear();
        for gy in 0..gh {
            let row = &px[gy * STEP * w..][..w];
            self.grid.extend(row.iter().step_by(STEP).take(gw).map(|&p| rules.is_orange(p)));
        }
        // Group touching orange cells, then check the shape of each group.
        for start in 0..self.grid.len() {
            if !self.grid[start] {
                continue;
            }
            self.grid[start] = false;
            self.stack.push(start);
            let (mut x0, mut x1, mut y0, mut y1) = (gw, 0, gh, 0);
            while let Some(i) = self.stack.pop() {
                let (x, y) = (i % gw, i / gw);
                x0 = x0.min(x);
                x1 = x1.max(x);
                y0 = y0.min(y);
                y1 = y1.max(y);
                for ny in y.saturating_sub(1)..=(y + 1).min(gh - 1) {
                    for nx in x.saturating_sub(1)..=(x + 1).min(gw - 1) {
                        let n = ny * gw + nx;
                        if self.grid[n] {
                            self.grid[n] = false;
                            self.stack.push(n);
                        }
                    }
                }
            }
            let (bw, bh) = ((x1 - x0 + 1) * STEP, (y1 - y0 + 1) * STEP);
            let (x, y) = (x0 * STEP, y0 * STEP);
            let verdict = rules.check(px, w, h, x, y, bw, bh);
            report([x, y, bw, bh], &verdict);
            if verdict.is_ok() {
                return Some(Button { x: (x + bw / 2) as i32, y: (y + bh / 2) as i32, w: bw as i32, h: bh as i32 });
            }
        }
        None
    }
}

impl Rules {
    /// Second pass: a disc that is mostly orange, has some dark icon/text in it,
    /// and has corners that are not orange (so squares are rejected).
    /// The error says which rule failed. Strings are only built for areas of button size.
    fn check(&self, px: &[u32], w: usize, h: usize, x0: usize, y0: usize, bw: usize, bh: usize) -> Result<(), String> {
        if bw < self.min_size || bh < self.min_size {
            return Err(String::new()); // empty = too small, very common, so no text is built
        }
        if bw > self.max_size || bh > self.max_size {
            return Err(format!("too big (max_size is {})", self.max_size));
        }
        if bw * 100 < bh * self.round || bh * 100 < bw * self.round {
            return Err(format!("not round, width and height differ too much (min_roundness is {})", self.round));
        }
        let (mut inside, mut orange, mut dark, mut outside, mut corner) = (0u32, 0u32, 0u32, 0u32, 0u32);
        for y in (y0..(y0 + bh).min(h)).step_by(2) {
            for x in (x0..(x0 + bw).min(w)).step_by(2) {
                let dx = (x as f32 - x0 as f32) / bw as f32 * 2.0 - 1.0;
                let dy = (y as f32 - y0 as f32) / bh as f32 * 2.0 - 1.0;
                let d = dx * dx + dy * dy;
                let p = px[y * w + x];
                if d < 0.90 {
                    inside += 1;
                    orange += self.is_orange(p) as u32;
                    dark += self.is_dark(p) as u32;
                } else if d > 1.25 {
                    outside += 1;
                    corner += self.is_orange(p) as u32;
                }
            }
        }
        let (o, d, c) = (orange * 100 / inside.max(1), dark * 100 / inside.max(1), corner * 100 / outside.max(1));
        if o < self.fill {
            Err(format!("only {o}% button colour inside (min_fill is {})", self.fill))
        } else if d < self.icon.0 || d > self.icon.1 {
            Err(format!("{d}% dark icon/text inside (min_icon is {}, max_icon is {})", self.icon.0, self.icon.1))
        } else if c > self.corners {
            Err(format!("corners are {c}% button colour, so it is not a circle (max_corners is {})", self.corners))
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const W: usize = 413;
    const H: usize = 340;

    fn sample() -> Vec<u32> {
        include_bytes!("../tests/pump.bgra").chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect()
    }

    fn near(b: Button, x: i32, y: i32, tol: i32) {
        assert!((b.x - x).abs() <= tol && (b.y - y).abs() <= tol, "{b:?}, wanted {x},{y}");
    }

    #[test]
    fn target_is_relative_to_match() {
        let mut d = Detector::new(&Settings::default());
        let b = Button { x: 240, y: -75, w: 80, h: 50 };
        d.pixel = crate::settings::Pixel(Some((19,0)));
        assert_eq!(d.target(b), b);
        d.source = (20,25);
        d.template = Some(Err(()));
        assert_eq!(d.target(b), Button { x: 279, y: -100, ..b });
    }

    #[test]
    fn finds_screenshot_button() {
        near(Detector::new(&Settings::default()).find(&sample(), W, H).unwrap(), 197, 150, 6);
    }

    /// A real full-screen frame with the brighter button and the orange PLAY button.
    #[test]
    fn finds_bright_button_not_play() {
        let px: Vec<u32> = include_bytes!("../tests/pump_bright_full.bgra").chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect();
        near(Detector::new(&Settings::default()).find(&px, 1920, 1080).unwrap(), 653, 542, 6);
        // Without the PUMP button nothing else in the scene may match.
        let mut none = px.clone();
        for y in 460..640 { for x in 570..740 { none[y * 1920 + x] = 0x0050A030; } }
        assert_eq!(Detector::new(&Settings::default()).find(&none, 1920, 1080), None);
    }

    #[test]
    fn finds_scaled_and_darkened() {
        let s = sample();
        for scale in [0.5f32, 0.75, 1.5, 2.0] {
            for dim in [100u32, 70] {
                let (w, h) = ((W as f32 * scale) as usize, (H as f32 * scale) as usize);
                let img: Vec<u32> = (0..w * h).map(|i| {
                    let (x, y) = ((i % w) as f32 / scale, (i / w) as f32 / scale);
                    let p = s[(y as usize).min(H - 1) * W + (x as usize).min(W - 1)];
                    let f = |sh: u32| ((p >> sh & 255) * dim / 100) << sh;
                    f(16) | f(8) | f(0)
                }).collect();
                let b = Detector::new(&Settings::default()).find(&img, w, h).unwrap_or_else(|| panic!("missed {scale} {dim}"));
                near(b, (197.0 * scale) as i32, (150.0 * scale) as i32, 8);
            }
        }
    }

    #[test]
    fn ignores_lookalikes() {
        // The scene without the button, a plain square, and a plain disc without icon.
        let mut s = sample();
        for y in 75..230 { for x in 118..275 { s[y * W + x] = 0x0050A030; } }
        assert_eq!(Detector::new(&Settings::default()).find(&s, W, H), None);
        let mut sq = s.clone();
        for y in 80..220 { for x in 120..260 { sq[y * W + x] = 0x00FF8A2B; } }
        assert_eq!(Detector::new(&Settings::default()).find(&sq, W, H), None);
        for y in 0..140i32 { for x in 0..140i32 {
            if (x - 70).pow(2) + (y - 70).pow(2) < 4900 { s[(y as usize + 80) * W + x as usize + 120] = 0x00FF8A2B; }
        } }
        assert_eq!(Detector::new(&Settings::default()).find(&s, W, H), None);
    }

    #[test]
    fn full_hd_speed() {
        let (s, w, h) = (sample(), 1920, 1080);
        let mut img = vec![0x0050A030u32; w * h];
        for y in 0..H { img[(y + 700) * w + 1400..][..W].copy_from_slice(&s[y * W..][..W]); }
        let mut d = Detector::new(&Settings::default());
        let t = std::time::Instant::now();
        for _ in 0..200 { near(std::hint::black_box(d.find(&img, w, h)).unwrap(), 1597, 850, 6); }
        println!("1080p detection: {:?} per frame", t.elapsed() / 200);
    }
}
