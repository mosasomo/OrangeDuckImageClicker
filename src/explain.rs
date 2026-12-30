//! Explains why the button was or was not found in a screenshot.
use crate::{detect::Detector, image::Image, settings::Settings};
use std::path::Path;

/// A short verdict, and the details behind it.
pub fn explain(set: &Settings, folder: &Path, path: &Path) -> (String, String) {
    let Some(img) = Image::load(path) else { return (format!("Could not open {}", path.display()), String::new()) };
    let (mut det, problem) = Detector::load(set, folder);
    if let Some(p) = problem { return (p, String::new()); }
    if det.uses_image() {
        let hit = det.find(&img.px, img.w, img.h);
        if let (Some(b), Some(m)) = (hit, det.best) {
            let p = det.target(b);
            return (format!("FOUND. {:.0}% match. Target pixel ({}, {}).", m.score * 100.0, p.x, p.y), String::new());
        }
        let score = det.best.map_or("Nothing similar was seen.".into(), |b| format!("Best match: {:.0}% at {},{}. It needs {}% (image_match).", b.score * 100.0, b.x + b.w / 2, b.y + b.h / 2, set.image_match));
        return (format!("NOT found. {score}"), String::new());
    }
    let (mut small, mut lines) = (0, Vec::new());
    let hit = det.scan(&img.px, img.w, img.h, |[x, y, w, h], verdict| match verdict {
        Ok(()) => lines.push(format!("MATCH  {w}x{h} at {x},{y}")),
        Err(e) if e.is_empty() => small += 1,
        Err(e) => lines.push(format!("REJECT  {w}x{h} at {x},{y}: {e}")),
    });
    let short = match (hit, lines.first()) {
        (Some(b), _) => format!("FOUND at {},{} ({} x {} pixels).", b.x, b.y, b.w, b.h),
        (None, Some(l)) => format!("NOT found. {l}"),
        (None, None) => "NOT found: nothing has the button's colour. Change button_color or raise color_tolerance.".into(),
    };
    if small > 0 { lines.push(format!("Ignored {small} small spots of that colour (min_size is {}).", set.min_size)); }
    (short, lines.join("\n"))
}
