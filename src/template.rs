//! Finds the user's own picture on screen. A shrunken search finds likely places, which are
//! then compared at full size. The comparison ignores overall brightness and contrast, so
//! buttons that light up or darken still match.
use crate::image::Image;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Match { pub x: usize, pub y: usize, pub w: usize, pub h: usize, /** 0 to 1 */ pub score: f32 }

struct Variant {
    w: usize,
    h: usize,
    // Shrunken picture: values and mask (1 = compare this pixel).
    cw: usize,
    ch: usize,
    values: Vec<i16>,
    mask: Vec<i16>,
    // Full-size sample points with their colour.
    points: Vec<(usize, usize, [i32; 3])>,
}

pub struct Template { variants: Vec<Variant>, shrink: usize, small: Vec<i16> }

fn rgb(p: u32) -> [i32; 3] { [(p >> 16 & 255) as i32, (p >> 8 & 255) as i32, (p & 255) as i32] }
fn gray(p: u32) -> i32 { let [r, g, b] = rgb(p); (2 * r + 5 * g + b) / 8 }

/// How alike two sets of values are, from their sums: 1 = same pattern.
fn correlation(n: i64, a: i64, b: i64, aa: i64, bb: i64, ab: i64) -> f32 {
    let (va, vb) = ((n * aa - a * a) as f64, (n * bb - b * b) as f64);
    // A much flatter area is not the picture, even if its noise happens to fit.
    if vb <= 0.0 || va < vb * 0.12 { return 0.0; }
    ((n * ab - a * b) as f64 / (va * vb).sqrt()) as f32
}

impl Template {
    /// `round` ignores the corners. `size_range` also tries bigger and smaller, in percent.
    pub fn new(img: &Image, round: bool, size_range: u32) -> Result<Template, String> {
        if img.w < 8 || img.h < 8 { return Err("The image is too small, it needs at least 8 x 8 pixels.".into()); }
        let steps = size_range.min(50) as i32 / 8;
        let scales: Vec<f32> = (-steps..=steps).map(|i| 1.0 + i as f32 * 0.08).filter(|s| img.w.min(img.h) as f32 * s >= 8.0).collect();
        let least = |s: f32| ((img.w as f32 * s) as usize, (img.h as f32 * s) as usize);
        let (sw, sh) = least(scales[0]);
        let mut shrink = (sw.min(sh) / 10).clamp(1, 8);
        while sw * sh / (shrink * shrink) > 4000 && sw.min(sh) / (shrink + 1) >= 6 { shrink += 1; }
        let variants = scales.iter().map(|&s| Variant::new(img, round, s, shrink)).collect::<Result<_, _>>()?;
        Ok(Template { variants, shrink, small: Vec::new() })
    }

    /// The best match, however weak it is.
    pub fn find(&mut self, px: &[u32], w: usize, h: usize) -> Option<Match> {
        let f = self.shrink;
        let (sw, sh) = (w / f, h / f);
        self.small.clear();
        for y in 0..sh {
            let start = self.small.len();
            self.small.resize(start + sw, 0);
            let mut sums = vec![0i32; sw];
            for row in 0..f {
                for (s, block) in sums.iter_mut().zip(px[(y * f + row) * w..][..w].chunks_exact(f)) {
                    for &p in block { *s += gray(p); }
                }
            }
            for (o, s) in self.small[start..].iter_mut().zip(sums) { *o = (s / (f * f) as i32) as i16; }
        }
        let mut best: Option<Match> = None;
        for v in &self.variants {
            for (cx, cy) in v.candidates(&self.small, sw, sh) {
                if let Some(m) = v.refine(px, w, h, cx * f, cy * f, f) {
                    if best.is_none_or(|b| m.score > b.score) { best = Some(m); }
                }
            }
        }
        best
    }
}

impl Variant {
    fn new(img: &Image, round: bool, scale: f32, f: usize) -> Result<Variant, String> {
        let (w, h) = (((img.w as f32 * scale).round() as usize).max(8), ((img.h as f32 * scale).round() as usize).max(8));
        // Resize, blending neighbouring pixels.
        let at = |x: usize, y: usize| -> ([i32; 3], bool) {
            let sx = ((x as f32 + 0.5) * img.w as f32 / w as f32 - 0.5).clamp(0.0, img.w as f32 - 1.0);
            let sy = ((y as f32 + 0.5) * img.h as f32 / h as f32 - 0.5).clamp(0.0, img.h as f32 - 1.0);
            let (x0, y0) = (sx as usize, sy as usize);
            let (x1, y1) = ((x0 + 1).min(img.w - 1), (y0 + 1).min(img.h - 1));
            let (tx, ty) = (sx - x0 as f32, sy - y0 as f32);
            let c = [(x0, y0, (1.0 - tx) * (1.0 - ty)), (x1, y0, tx * (1.0 - ty)), (x0, y1, (1.0 - tx) * ty), (x1, y1, tx * ty)];
            let mut out = [0.0f32; 3];
            for (px, py, k) in c { for (o, v) in out.iter_mut().zip(rgb(img.px[py * img.w + px])) { *o += v as f32 * k; } }
            let solid = img.px[(sy.round() as usize) * img.w + sx.round() as usize] >> 24 >= 128;
            let (dx, dy) = ((x as f32 + 0.5) / w as f32 * 2.0 - 1.0, (y as f32 + 0.5) / h as f32 * 2.0 - 1.0);
            (out.map(|v| v.round() as i32), solid && (!round || dx * dx + dy * dy <= 0.92))
        };
        let pixels: Vec<([i32; 3], bool)> = (0..w * h).map(|i| at(i % w, i / w)).collect();
        let used = pixels.iter().filter(|p| p.1).count();
        if used < 40 { return Err("Too much of the image is see-through.".into()); }

        let step = ((used as f32 / 1000.0).sqrt() as usize).max(1);
        let points: Vec<_> = (0..h).step_by(step).flat_map(|y| (0..w).step_by(step).map(move |x| (x, y)))
            .filter(|&(x, y)| pixels[y * w + x].1).map(|(x, y)| (x, y, pixels[y * w + x].0)).collect();
        let all: Vec<f32> = points.iter().flat_map(|p| p.2).map(|v| v as f32).collect();
        let mean = all.iter().sum::<f32>() / all.len() as f32;
        // Per channel, so one flat colour is recognised as flat.
        let spread = (0..3).map(|c| {
            let m = points.iter().map(|p| p.2[c] as f32).sum::<f32>() / points.len() as f32;
            points.iter().map(|p| (p.2[c] as f32 - m).powi(2)).sum::<f32>() / points.len() as f32
        }).fold(0.0f32, f32::max).sqrt();
        if spread < 6.0 || !mean.is_finite() { return Err("The image is just one flat colour. Include an icon, text or an edge.".into()); }

        let (cw, ch) = (w / f, h / f);
        let (mut values, mut mask) = (Vec::new(), Vec::new());
        for cy in 0..ch { for cx in 0..cw {
            let (mut sum, mut n) = (0, 0);
            for y in cy * f..cy * f + f { for x in cx * f..cx * f + f {
                let (c, on) = pixels[y * w + x];
                if on { sum += (2 * c[0] + 5 * c[1] + c[2]) / 8; n += 1; }
            } }
            let on = n * 4 >= (f * f * 3) as i32;
            values.push(if on { (sum / n) as i16 } else { 0 });
            mask.push(on as i16);
        } }
        Ok(Variant { w, h, cw, ch, values, mask, points })
    }

    /// Up to ten separate places in the shrunken picture that look most alike.
    fn candidates(&self, img: &[i16], sw: usize, sh: usize) -> Vec<(usize, usize)> {
        if sw < self.cw || sh < self.ch { return Vec::new(); }
        let n = self.mask.iter().map(|&m| m as i64).sum::<i64>();
        let t = self.values.iter().map(|&v| v as i64).sum::<i64>();
        let tt = self.values.iter().map(|&v| v as i64 * v as i64).sum::<i64>();
        let mut found: Vec<(f32, usize, usize)> = Vec::new();
        for y in 0..=sh - self.ch { for x in 0..=sw - self.cw {
            let (mut a, mut aa, mut ab) = (0i64, 0i64, 0i64);
            for r in 0..self.ch {
                let row = &img[(y + r) * sw + x..][..self.cw];
                let (vals, mask) = (&self.values[r * self.cw..][..self.cw], &self.mask[r * self.cw..][..self.cw]);
                let (mut s, mut ss, mut st) = (0i32, 0i32, 0i32);
                for ((&v, &t), &m) in row.iter().zip(vals).zip(mask) {
                    let v = v * m;
                    s += v as i32;
                    ss += v as i32 * v as i32;
                    st += v as i32 * t as i32;
                }
                a += s as i64;
                aa += ss as i64;
                ab += st as i64;
            }
            let c = correlation(n, a, t, aa, tt, ab);
            if c > 0.3 { found.push((c, x, y)); }
        } }
        found.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        let (dx, dy) = ((self.cw / 3).max(2), (self.ch / 3).max(2));
        let mut out: Vec<(usize, usize)> = Vec::new();
        for (_, x, y) in found {
            if out.iter().all(|&(ox, oy)| ox.abs_diff(x) >= dx || oy.abs_diff(y) >= dy) {
                out.push((x, y));
                if out.len() == 10 { break; }
            }
        }
        out
    }

    fn compare(&self, px: &[u32], w: usize, x: usize, y: usize, every: usize) -> f32 {
        let (mut n, mut a, mut b, mut aa, mut bb, mut ab) = (0i64, 0i64, 0i64, 0i64, 0i64, 0i64);
        for &(dx, dy, t) in self.points.iter().step_by(every) {
            for (v, t) in rgb(px[(y + dy) * w + x + dx]).into_iter().zip(t) {
                let (v, t) = (v as i64, t as i64);
                n += 1;
                a += v;
                b += t;
                aa += v * v;
                bb += t * t;
                ab += v * t;
            }
        }
        correlation(n, a, b, aa, bb, ab)
    }

    /// Finds the exact position near a likely place.
    fn refine(&self, px: &[u32], w: usize, h: usize, x: usize, y: usize, f: usize) -> Option<Match> {
        if self.w > w || self.h > h { return None; }
        let around = |x: usize, y: usize, by: usize, every: usize| {
            let (mx, my) = (w - self.w, h - self.h);
            (y.saturating_sub(by)..=(y + by).min(my)).flat_map(|py| (x.saturating_sub(by)..=(x + by).min(mx)).map(move |px| (px, py)))
                .map(|(qx, qy)| (self.compare(px, w, qx, qy, every), qx, qy)).max_by(|a, b| a.0.total_cmp(&b.0))
        };
        let (_, x, y) = around(x, y, f, (self.points.len() / 200).max(1))?;
        let (score, x, y) = around(x, y, 1, 1)?;
        Some(Match { x, y, w: self.w, h: self.h, score })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(bytes: &[u8], w: usize) -> Image {
        let px: Vec<u32> = bytes.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap()) | 0xFF000000).collect();
        Image { w, h: px.len() / w, px }
    }
    fn crop(i: &Image, x: usize, y: usize, w: usize, h: usize) -> Image {
        Image { w, h, px: (0..h).flat_map(|r| i.px[(y + r) * i.w + x..][..w].to_vec()).collect() }
    }
    fn full() -> Image { frame(include_bytes!("../tests/pump_bright_full.bgra"), 1920) }

    /// Cut from the first screenshot, looked for in the other one, where the button is brighter.
    #[test]
    fn finds_button_from_another_screenshot() {
        let button = crop(&frame(include_bytes!("../tests/pump.bgra"), 413), 124, 79, 146, 140);
        let mut t = Template::new(&button, true, 0).unwrap();
        let mut f = full();
        let start = std::time::Instant::now();
        let m = t.find(&f.px, f.w, f.h).unwrap();
        println!("button: {m:?} in {:?}", start.elapsed());
        assert!((m.x + m.w / 2).abs_diff(653) < 6 && (m.y + m.h / 2).abs_diff(541) < 8 && m.score > 0.8);
        for y in 460..640 { for x in 570..740 { f.px[y * 1920 + x] = 0xFF50A030; } }
        let none = t.find(&f.px, f.w, f.h).map_or(0.0, |m| m.score);
        println!("best without the button: {none}");
        assert!(none < 0.7);
    }

    #[test]
    fn finds_other_things_and_sizes() {
        let f = full();
        for (x, y, w, h, round) in [(847, 797, 226, 72, false), (1860, 12, 42, 42, true), (185, 22, 22, 24, false), (920, 940, 84, 40, false)] {
            let mut t = Template::new(&crop(&f, x, y, w, h), round, 0).unwrap();
            let start = std::time::Instant::now();
            let m = t.find(&f.px, f.w, f.h).unwrap();
            println!("{w}x{h}: score {:.2} in {:?}", m.score, start.elapsed());
            assert!((m.x, m.y) == (x, y) && m.score > 0.99, "{m:?}");
        }
        // A picture 15% too big is found when other sizes are allowed.
        let c = crop(&f, 580, 470, 146, 146);
        let big = Image { w: 168, h: 168, px: (0..168 * 168).map(|i| c.px[(i / 168 * 146 / 168) * 146 + i % 168 * 146 / 168]).collect() };
        let m = Template::new(&big, true, 20).unwrap().find(&f.px, f.w, f.h).unwrap();
        assert!(m.x.abs_diff(580) < 8 && m.y.abs_diff(470) < 8 && m.score > 0.8, "{m:?}");
    }

    #[test]
    fn refuses_useless_images() {
        assert!(Template::new(&Image { w: 40, h: 40, px: vec![0xFFFF8A2B; 1600] }, false, 0).is_err());
        assert!(Template::new(&Image { w: 40, h: 40, px: vec![0x00FF8A2B; 1600] }, false, 0).is_err());
        assert!(Template::new(&Image { w: 4, h: 40, px: vec![0; 160] }, false, 0).is_err());
    }
}
