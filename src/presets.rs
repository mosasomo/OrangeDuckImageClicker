//! Recommended values, ready-made presets, and the user's own presets.
use crate::settings::{current_name, Settings};
use std::{fs, path::{Path, PathBuf}};

/// Good values for the basic settings. Every other setting falls back to its default.
const RECOMMENDED: &[(&str, &str)] = &[
    ("click", "on"), ("check_every_ms", "100"), ("after_press_ms", "150"), ("hold_ms", "35"), ("move_mouse_back", "on"),
    ("keep_awake", "on"), ("background_mode", "on"), ("switch_wait_ms", "10"), ("refocus_after_idle_s", "60"),
    ("image_match", "80"), ("volume", "40"),
];

pub struct Preset { pub name: &'static str, pub help: &'static str, values: &'static [(&'static str, &'static str)] }

/// Each one sets everything the others touch, so switching between them leaves nothing behind.
pub const READY_MADE: &[Preset] = &[
    Preset { name: "Recommended", help: "A good balance of speed and CPU use, with sounds and the box.", values: &[
        ("click", "on"), ("check_every_ms", "100"), ("after_press_ms", "150"), ("hold_ms", "35"), ("switch_wait_ms", "10"), ("move_mouse_back", "on"),
        ("keep_awake", "on"), ("background_mode", "on"), ("fake_monitor", "off"), ("sounds", "on"), ("show_box", "on")] },
    Preset { name: "Fastest", help: "Presses as soon as possible. Uses about a third of one CPU core.", values: &[
        ("click", "on"), ("check_every_ms", "1"), ("after_press_ms", "50"), ("hold_ms", "15"), ("switch_wait_ms", "5"), ("move_mouse_back", "on"),
        ("keep_awake", "on"), ("background_mode", "on"), ("fake_monitor", "off"), ("sounds", "on"), ("show_box", "on")] },
    Preset { name: "Low CPU", help: "Checks twice a second. For slow PCs, or buttons that stay up for a while.", values: &[
        ("click", "on"), ("check_every_ms", "500"), ("after_press_ms", "500"), ("hold_ms", "35"), ("switch_wait_ms", "10"), ("move_mouse_back", "on"),
        ("keep_awake", "on"), ("background_mode", "on"), ("fake_monitor", "off"), ("sounds", "off"), ("show_box", "off")] },
    Preset { name: "Fake monitor AFK", help: "The game runs on the fake monitor, without sounds or a box. Needs the display driver.", values: &[
        ("click", "on"), ("check_every_ms", "100"), ("after_press_ms", "150"), ("hold_ms", "35"), ("switch_wait_ms", "10"), ("move_mouse_back", "on"),
        ("keep_awake", "on"), ("background_mode", "on"), ("fake_monitor", "on"), ("sounds", "off"), ("show_box", "off")] },
    Preset { name: "Watch only", help: "Never presses. Shows the box and plays a sound when the button appears.", values: &[
        ("click", "off"), ("check_every_ms", "100"), ("after_press_ms", "150"), ("hold_ms", "35"), ("switch_wait_ms", "10"), ("move_mouse_back", "on"),
        ("keep_awake", "on"), ("background_mode", "on"), ("fake_monitor", "off"), ("sounds", "on"), ("sound_found", "on"), ("show_box", "on")] },
];

impl Preset {
    pub fn apply(&self, s: &mut Settings) { for (k, v) in self.values { s.set(k, v); } }
    /// True if all its values are in use right now.
    pub fn active(&self, s: &Settings) -> bool { self.values.iter().all(|(k, v)| s.get(k) == *v) }
}

/// The recommended value, if this is one of the basic settings.
pub fn recommended(name: &str) -> Option<&'static str> { RECOMMENDED.iter().find(|(n, _)| *n == name).map(|(_, v)| *v) }

/// What a double-click restores: the recommended value, or else the default.
pub fn restore_value(name: &str) -> String { recommended(name).map_or_else(|| Settings::default().get(name), String::from) }

/// Shortcuts stay as they are when a preset is loaded.
fn belongs(name: &str) -> bool { !name.starts_with("key_") }

/// Makes a typed name safe to use as a file name.
pub fn clean_name(name: &str) -> String {
    let s: String = name.chars().filter(|c| !c.is_control() && !"<>:\"/\\|?*#=".contains(*c)).take(24).collect();
    s.trim().trim_end_matches('.').to_string()
}

/// The user's own presets, one file each in the "presets" folder next to the program.
pub struct Own { folder: PathBuf }

impl Own {
    pub fn new(program_folder: &Path) -> Own { Own { folder: program_folder.join("presets") } }

    fn file(&self, name: &str, kind: &str) -> PathBuf { self.folder.join(format!("{name}.{kind}")) }

    pub fn names(&self) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(&self.folder).into_iter().flatten().flatten().map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "txt")).filter_map(|p| Some(p.file_stem()?.to_str()?.to_string())).collect();
        v.sort_by_key(|n| n.to_lowercase());
        v
    }

    /// Saves the settings, and a copy of the picture in use, so a later picture cannot change the preset.
    pub fn save(&self, name: &str, s: &Settings) -> std::io::Result<()> {
        fs::create_dir_all(&self.folder)?;
        let mut s = s.clone();
        let picture = self.folder.with_file_name(&s.image);
        if s.image != "none" && picture.is_file() {
            let copy = self.file(name, "png");
            if copy != picture { fs::copy(&picture, &copy)?; }
            s.image = format!("presets/{name}.png");
        }
        fs::write(self.file(name, "txt"), s.to_text())
    }

    /// Settings the preset does not mention, such as ones added later, keep their value.
    pub fn load(&self, name: &str, s: &mut Settings) -> std::io::Result<()> {
        let text = fs::read_to_string(self.file(name, "txt"))?;
        // Presets saved before pixel selection always pressed the centre.
        if text.lines().any(|l| l.split_once('=').is_some_and(|(k,_)| k.trim() == "image")) {
            s.click_pixel = Default::default();
        }
        for line in text.lines() {
            let Some((k, v)) = line.split('#').next().unwrap_or("").split_once('=') else { continue };
            if belongs(k.trim()) { s.set(current_name(k.trim()), v); }
        }
        Ok(())
    }

    /// The picture stays if it is in use right now.
    pub fn delete(&self, name: &str, s: &Settings) -> std::io::Result<()> {
        if s.image != format!("presets/{name}.png") { let _ = fs::remove_file(self.file(name, "png")); }
        fs::remove_file(self.file(name, "txt"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_built_in_values_work() {
        for (k, v) in RECOMMENDED.iter().chain(READY_MADE.iter().flat_map(|p| p.values)) {
            let mut s = Settings::default();
            assert!(s.set(k, v) && s.get(k) == *v, "{k} = {v}");
        }
        for p in READY_MADE {
            let mut s = Settings::default();
            for other in READY_MADE { other.apply(&mut s); p.apply(&mut s); assert!(p.active(&s), "{}", p.name); }
            assert_eq!(READY_MADE.iter().filter(|q| q.active(&s)).count(), 1);
        }
        // The first preset and the double-click must agree.
        for (k, v) in READY_MADE[0].values { if let Some(r) = recommended(k) { assert_eq!(r, *v, "{k}"); } }
    }

    #[test]
    fn own_presets() {
        let dir = std::env::temp_dir().join(format!("orangeduck-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("button-image.png"), "first").unwrap();
        let own = Own::new(&dir);
        assert!(own.names().is_empty());
        let mut s = Settings::default();
        for (k, v) in [("image", "button-image.png"), ("hold_ms", "77"), ("key_box", "F9")] { s.set(k, v); }
        own.save("My game", &s).unwrap();
        fs::write(dir.join("button-image.png"), "second").unwrap();
        let mut t = Settings::default();
        own.load("My game", &mut t).unwrap();
        assert_eq!((t.hold_ms, t.image.as_str(), t.get("key_box")), (77, "presets/My game.png", Settings::default().get("key_box")));
        assert_eq!(fs::read_to_string(dir.join(&t.image)).unwrap(), "first");
        own.save("My game", &t).unwrap(); // saving over itself keeps the picture
        assert_eq!(fs::read_to_string(dir.join(&t.image)).unwrap(), "first");
        own.delete("My game", &t).unwrap();
        assert!(own.names().is_empty() && dir.join(&t.image).exists());
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(clean_name("  a/b:c#1.. "), "abc1");
    }
}
