//! Settings stored in settings.txt next to the program. Edits apply when the file is saved.
use std::{fs, path::PathBuf, time::SystemTime};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

/// What sort of control the settings window shows.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind { Switch, Number, Text, Color, Key, Press }

/// Describes one setting for the settings window.
#[allow(dead_code)]
pub struct Field { pub section: &'static str, pub name: &'static str, pub help: &'static str, pub kind: Kind }

/// How one kind of value is read from and written to the file.
trait Value: Sized {
    const KIND: Kind;
    fn read(s: &str) -> Option<Self>;
    fn write(&self) -> String;
}

impl Value for bool {
    const KIND: Kind = Kind::Switch;
    fn read(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "on" | "true" | "yes" | "1" => Some(true),
            "off" | "false" | "no" | "0" => Some(false),
            _ => None,
        }
    }
    fn write(&self) -> String { if *self { "on" } else { "off" }.into() }
}

impl Value for u32 {
    const KIND: Kind = Kind::Number;
    fn read(s: &str) -> Option<Self> { s.parse().ok().filter(|&n| n <= 100_000_000) }
    fn write(&self) -> String { self.to_string() }
}

impl Value for String {
    const KIND: Kind = Kind::Text;
    fn read(s: &str) -> Option<Self> { (!s.is_empty()).then(|| s.into()) }
    fn write(&self) -> String { self.clone() }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color(pub [u32; 3]);

impl Color {
    /// The 0x00BBGGRR form Windows draws with.
    #[allow(dead_code)]
    pub fn bgr(self) -> u32 { self.0[2] << 16 | self.0[1] << 8 | self.0[0] }
}

impl Value for Color {
    const KIND: Kind = Kind::Color;
    fn read(s: &str) -> Option<Self> {
        let v: Vec<u32> = s.split(',').map(|p| p.trim().parse().ok().filter(|&n| n < 256)).collect::<Option<_>>()?;
        Some(Color(v.try_into().ok()?))
    }
    fn write(&self) -> String { format!("{}, {}, {}", self.0[0], self.0[1], self.0[2]) }
}

/// A shortcut such as F1 or Ctrl+Shift+B.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key { pub mods: u32, pub vk: u32 }

const NAMED: [(&str, u16); 12] = [
    ("Insert", VK_INSERT), ("Delete", VK_DELETE), ("Home", VK_HOME), ("End", VK_END), ("PageUp", VK_PRIOR), ("PageDown", VK_NEXT),
    ("Pause", VK_PAUSE), ("ScrollLock", VK_SCROLL), ("Space", VK_SPACE), ("Tab", VK_TAB), ("Escape", VK_ESCAPE), ("Enter", VK_RETURN),
];
const MODS: [(&str, u32); 4] = [("Ctrl", MOD_CONTROL), ("Alt", MOD_ALT), ("Shift", MOD_SHIFT), ("Win", MOD_WIN)];

impl Value for Key {
    const KIND: Kind = Kind::Key;
    fn read(s: &str) -> Option<Self> {
        let parts: Vec<&str> = s.split('+').map(str::trim).collect();
        let (key, mods) = parts.split_last()?;
        let mut m = 0;
        for p in mods { m |= MODS.iter().find(|(n, _)| n.eq_ignore_ascii_case(p))?.1; }
        let up = key.to_ascii_uppercase();
        let vk = if let [c @ (b'A'..=b'Z' | b'0'..=b'9')] = up.as_bytes() {
            *c as u32
        } else if let Some(n) = up.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=24).contains(n)) {
            VK_F1 as u32 + n - 1
        } else {
            NAMED.iter().find(|(n, _)| n.eq_ignore_ascii_case(key))?.1 as u32
        };
        Some(Key { mods: m, vk })
    }
    fn write(&self) -> String {
        let mut s: String = MODS.iter().filter(|(_, m)| self.mods & m != 0).map(|(n, _)| format!("{n}+")).collect();
        match self.vk {
            v @ (0x30..=0x39 | 0x41..=0x5A) => s.push(v as u8 as char),
            v @ 0x70..=0x87 => s += &format!("F{}", v - 0x6F),
            v => s += NAMED.iter().find(|(_, k)| *k as u32 == v).map_or("?", |(n, _)| n),
        }
        s
    }
}

impl std::fmt::Display for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { f.write_str(&self.write()) }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press { Left, Right, Middle, Keyboard(Key) }

impl Value for Press {
    const KIND: Kind = Kind::Press;
    fn read(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            "middle" => Some(Self::Middle),
            _ => Key::read(s).filter(|k| k.mods == 0).map(Self::Keyboard),
        }
    }
    fn write(&self) -> String {
        match self {
            Self::Left => "Left".into(), Self::Right => "Right".into(),
            Self::Middle => "Middle".into(), Self::Keyboard(k) => k.write(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pixel(pub Option<(usize, usize)>);

impl Value for Pixel {
    const KIND: Kind = Kind::Text;
    fn read(s: &str) -> Option<Self> {
        if s.eq_ignore_ascii_case("center") { return Some(Self(None)); }
        let (x, y) = s.split_once(',')?;
        Some(Self(Some((x.trim().parse().ok()?, y.trim().parse().ok()?))))
    }
    fn write(&self) -> String {
        self.0.map_or_else(|| "center".into(), |(x,y)| format!("{x},{y}"))
    }
}

impl Pixel {
    pub fn at(self, (w,h): (usize,usize)) -> (usize,usize) {
        self.0.filter(|&(x,y)| x < w && y < h).unwrap_or((w/2,h/2))
    }
    #[allow(dead_code)]
    pub fn scaled(self, source: (usize,usize), (w,h): (usize,usize)) -> (usize,usize) {
        if self.0.is_none() { return (w/2,h/2); }
        let (x,y) = self.at(source);
        let scale = |p: usize, src: usize, dst: usize| (p * (dst-1) + (src-1)/2) / (src-1);
        (scale(x,source.0,w), scale(y,source.1,h))
    }
}

/// Settings that were renamed still work under their old name.
pub fn current_name(name: &str) -> &str { if name == "hidden_screen" { "fake_monitor" } else { name } }

/// Builds the Settings struct, its defaults, and reading and writing, from one list.
macro_rules! settings {
    ($( [$section:literal] $( $name:ident : $ty:ty = $default:expr, $help:literal; )+ )+) => {
        #[derive(Clone, Debug, PartialEq)]
        pub struct Settings { $($( pub $name: $ty, )+)+ }

        impl Default for Settings {
            fn default() -> Self { Settings { $($( $name: $default, )+)+ } }
        }

        impl Settings {
            /// Reads the file text. Also returns a list of problems and of settings that are missing.
            pub fn parse(text: &str) -> (Self, Vec<String>, bool) {
                let mut s = Settings::default();
                let (mut problems, mut found, mut renamed) = (Vec::new(), 0, false);
                for line in text.trim_start_matches('\u{feff}').lines() {
                    let Some((k, v)) = line.split('#').next().unwrap_or("").split_once('=') else { continue };
                    let (old, v) = (k.trim(), v.trim());
                    let k = current_name(old);
                    renamed |= k != old;
                    match k {
                        $($( stringify!($name) => {
                            found += 1;
                            match <$ty as Value>::read(v) {
                                Some(v) => s.$name = v,
                                None => problems.push(format!("settings.txt: \"{v}\" does not work for {k}, using {}", s.$name.write())),
                            }
                        } )+)+
                        _ => problems.push(format!("settings.txt: unknown setting \"{k}\"")),
                    }
                }
                let total = [$($( stringify!($name), )+)+].len();
                (s, problems, found < total || renamed)
            }

            #[allow(dead_code)]
            pub const FIELDS: &'static [Field] = &[
                $($( Field { section: $section, name: stringify!($name), help: $help, kind: <$ty as Value>::KIND }, )+)+
            ];

            /// A setting's value as written in the file.
            #[allow(dead_code)]
            pub fn get(&self, name: &str) -> String {
                match name {
                    $($( stringify!($name) => self.$name.write(), )+)+
                    _ => String::new(),
                }
            }

            /// Changes a setting from text. False if the text does not work for it.
            #[allow(dead_code)]
            pub fn set(&mut self, name: &str, text: &str) -> bool {
                match name {
                    $($( stringify!($name) => <$ty as Value>::read(text.trim()).map(|v| self.$name = v).is_some(), )+)+
                    _ => false,
                }
            }

            pub fn to_text(&self) -> String {
                let mut t = String::from("# OrangeDuck Image Clicker settings. Changes apply about a second after you save this file.\r\n# Delete a line to get its default back.\r\n");
                $(
                    t += &format!("\r\n# ---- {} ----\r\n", $section);
                    $( t += &format!("{:<38} # {}\r\n", format!("{} = {}", stringify!($name), self.$name.write()), $help); )+
                )+
                t
            }
        }
    };
}

const fn key(mods: u32, vk: u16) -> Key { Key { mods, vk: vk as u32 } }

settings! {
    ["Shortcuts (examples: F1, Ctrl+F2, Alt+Shift+B, Insert)"]
    key_pause: Key = key(0, VK_F1), "pause / resume";
    key_quit: Key = key(0, VK_F3), "quit";
    key_sounds: Key = key(0, VK_F2), "all sounds on / off";
    key_box: Key = key(MOD_CONTROL, VK_F2), "box on / off";

    ["Pressing"]
    click: bool = true, "off = only show the box and play sounds, never press";
    on_find: Press = Press::Left, "mouse button or single key to press when a match is found";
    check_every_ms: u32 = 1, "wait between screen checks; higher uses less CPU, 100 is good for AFK";
    after_press_ms: u32 = 50, "wait after a press before looking again";
    hold_ms: u32 = 35, "how long the mouse button is held; try 60 if presses do not register";
    move_mouse_back: bool = true, "put the cursor back after a press";

    ["AFK"]
    keep_awake: bool = true, "stop the PC and screen from sleeping while on";
    background_mode: bool = true, "also watch the game while other windows cover it; switches to it for a moment to press, then back";
    switch_wait_ms: u32 = 10, "how long the game gets to notice a switch in background mode; raise it if presses do not register";
    refocus_after_idle_s: u32 = 60, "bring the game to the front after this many seconds without input; 0 = never. With background mode: only if minimised";
    game_exe: String = "RobloxPlayerBeta.exe".into(), "program name of the game";

    ["Fake monitor"]
    fake_monitor: bool = false, "run the game on a monitor that only exists in Windows while the clicker is on. Pausing or stopping brings it back";

    ["Image (look for your own picture instead of the orange button)"]
    image: String = "none".into(), "picture file next to this one, or none. With a picture, the colour and shape settings are not used";
    click_pixel: Pixel = Pixel(None), "center or zero-based x,y in the original image";
    image_match: u32 = 80, "how alike it must be, in percent; lower finds more, but also wrong things";
    image_round: bool = false, "ignore the corners of the picture, for round buttons";
    image_size_range: u32 = 0, "also look for it this much bigger and smaller, in percent; slower";

    ["Detection: colour"]
    button_color: Color = Color([255, 138, 43]), "main colour of the button: red, green, blue";
    color_tolerance: u32 = 5, "how far the colour may be off, in percent; higher finds more, but also wrong things";
    max_white: u32 = 35, "how much white may be mixed in (the button lights up), in percent";
    min_brightness: u32 = 130, "darkest accepted button, 0 to 255";
    icon_darkness: u32 = 45, "the hand and text are darker than this, 0 to 255";

    ["Detection: shape"]
    min_size: u32 = 60, "smallest button, in pixels";
    max_size: u32 = 420, "biggest button, in pixels";
    min_roundness: u32 = 82, "how equal width and height must be, in percent";
    min_fill: u32 = 70, "how much of the circle must have the button colour, in percent";
    min_icon: u32 = 3, "least dark icon and text in the circle, in percent";
    max_icon: u32 = 24, "most dark icon and text in the circle, in percent";
    max_corners: u32 = 24, "how much button colour may be in the corners, in percent; rejects squares";

    ["Detection: part of the game window to search, in percent (0, 0, 100, 100 = all of it)"]
    show_search_area: bool = true, "darken the rest of the screen while the Search area page is open";
    search_left: u32 = 0, "left edge of the searched part";
    search_top: u32 = 0, "top edge of the searched part";
    search_right: u32 = 100, "right edge of the searched part";
    search_bottom: u32 = 100, "bottom edge of the searched part";

    ["Sounds"]
    sounds: bool = true, "all sounds";
    sound_toggle: bool = true, "pausing, resuming, switching the box or sounds, quitting";
    sound_found: bool = true, "the button appeared";
    sound_click: bool = true, "the button was pressed";
    sound_game: bool = true, "the game was found or closed";
    volume: u32 = 40, "0 to 100";

    ["Box"]
    show_box: bool = true, "box around the detected button";
    box_found_color: Color = Color([255, 229, 0]), "colour when found";
    box_pressed_color: Color = Color([64, 255, 64]), "colour after a press";
    box_thickness: u32 = 4, "line width in pixels";
    box_stays_ms: u32 = 700, "shortest time the box stays visible";
}

pub struct SettingsFile { pub path: PathBuf, seen: Option<SystemTime> }

impl SettingsFile {
    pub fn open() -> (Self, Settings) {
        let path = std::env::current_exe().unwrap_or_default().with_file_name("settings.txt");
        let mut file = SettingsFile { path, seen: None };
        let s = file.changed().unwrap_or_default();
        if !file.path.exists() { file.save(&s); }
        (file, s)
    }

    pub fn folder(&self) -> &std::path::Path { self.path.parent().unwrap_or(&self.path) }

    /// When the user's picture was last changed, to notice a new one with the same name.
    pub fn picture_time(&self, s: &Settings) -> Option<SystemTime> { fs::metadata(self.folder().join(&s.image)).ok()?.modified().ok() }

    fn modified(&self) -> Option<SystemTime> { fs::metadata(&self.path).ok()?.modified().ok() }

    /// New settings if the file was edited since the last look.
    pub fn changed(&mut self) -> Option<Settings> {
        let now = self.modified()?;
        if self.seen == Some(now) { return None; }
        let text = fs::read_to_string(&self.path).ok()?;
        // Some editors empty the file just before writing it. Look again later.
        if text.trim().is_empty() { return None; }
        self.seen = Some(now);
        let (s, problems, missing) = Settings::parse(&text);
        for p in &problems { crate::say!("{p}"); }
        // Add settings the file does not have yet, but never overwrite a file with a typo in it.
        if missing && problems.is_empty() { self.save(&s); }
        Some(s)
    }

    pub fn save(&mut self, s: &Settings) {
        // Written beside it and swapped in, so the other program never reads half a file.
        let temp = self.path.with_extension(format!("{}.tmp", std::process::id()));
        if let Err(e) = fs::write(&temp, s.to_text()).and_then(|_| fs::rename(&temp, &self.path)) { crate::say!("Could not save settings.txt: {e}"); }
        self.seen = self.modified();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn press_and_pixel() {
        for name in ["Left", "Right", "Middle", "Space", "E", "F8"] {
            let mut s = Settings::default();
            assert!(s.set("on_find", name));
            assert!(s.set("click_pixel", "99,0"));
            assert_eq!(s.get("on_find"), name);
            assert_eq!(s.click_pixel.scaled((100,80),(50,40)), (49,0));
            assert_eq!(Settings::parse(&s.to_text()), (s,vec![],false));
        }
        let mut s = Settings::default();
        assert!(!s.set("on_find","Ctrl+B"));
        assert!(!s.set("click_pixel","-1,3"));
        assert_eq!(s.click_pixel.scaled((30,40),(20,32)), (10,16));
    }

    #[test]
    fn round_trip() {
        let s = Settings {
            sounds: false, volume: 7, button_color: Color([1, 2, 3]), game_exe: "a b.exe".into(),
            key_box: key(MOD_CONTROL | MOD_SHIFT, VK_B), key_quit: key(MOD_ALT, VK_INSERT), key_pause: key(0, VK_F12), ..Default::default()
        };
        assert_eq!(Settings::parse(&s.to_text()), (s, vec![], false));
    }

    #[test]
    fn old_file_and_typos() {
        let (s, problems, missing) = Settings::parse("volume = 12 # loud\nshow_box = off");
        assert!(s.volume == 12 && !s.show_box && problems.is_empty() && missing);
        let renamed = Settings::default().to_text().replace("fake_monitor = off", "hidden_screen = on");
        let (s, problems, rewrite) = Settings::parse(&renamed);
        assert!(s.fake_monitor && problems.is_empty() && rewrite);
        let (s, problems, _) = Settings::parse("key_box = Ctrl+Banana\nbutton_color = 300, 1, 2\nvolum = 3\nhold_ms = -4");
        assert_eq!((problems.len(), s), (4, Settings::default()));
    }
}
