//! OrangeDuck Image Clicker UI: pixel-art window for editing settings.txt. Every change is saved at once, and the
//! running clicker picks it up within about a second. All artwork is drawn in code.
#![windows_subsystem = "windows"]

#[path = "../settings.rs"]
mod settings;
#[path = "../detect.rs"]
mod detect;
#[path = "../explain.rs"]
mod explain;
#[path = "../image.rs"]
mod image;
#[path = "../log.rs"]
mod log;
#[path = "../template.rs"]
mod template;
#[path = "../presets.rs"]
mod presets;
#[path = "../display.rs"]
mod display;
#[path = "../control.rs"]
mod control;
#[path = "../game.rs"]
mod game;
#[path = "../picker.rs"]
mod picker;

use control::Status;
use image::Image;
use settings::{Field, Key, Kind, Settings, SettingsFile};
use std::{cell::RefCell, mem::zeroed, ptr::{null, null_mut}, sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed}};
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*, System::{DataExchange::*, Ole::*}, UI::{Controls::Dialogs::*, HiDpi::*, Shell::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*}};

/// The picture is drawn at this size, then enlarged by a whole number.
const W: i32 = 520;
const H: i32 = 320;

// Colours, 0xRRGGBB.
const MAT: u32 = 0x1B2030;
const MAT_STUD: u32 = 0x242B40;
const PANEL: u32 = 0x2C3450;
const PANEL_HI: u32 = 0x3A4468;
const INK: u32 = 0x10131E;
const CREAM: u32 = 0xF6E9D2;
const DIM: u32 = 0x98A0BC;
const ORANGE: u32 = 0xFF8A2B;
const ORANGE_LO: u32 = 0xB9551A;
const STEEL: u32 = 0xB8C2D6;
const GREEN: u32 = 0x5FD38A;

const SIDE: i32 = 122; // sidebar width
const LEFT: i32 = 146; // labels
const CTRL: i32 = 300; // controls
const RIGHT: i32 = 500;
/// Largest space for the picture of the fake monitor.
const SCREEN: Area = Area { x: LEFT, y: 78, w: RIGHT - LEFT, h: 158 };
const WM_KEY_CAUGHT: u32 = WM_APP + 1;
const WM_START_PICK: u32 = WM_APP + 2;
/// Four percentages packed in wParam, or usize::MAX if cancelled. lParam 1: the game was not found.
pub const WM_PICKED: u32 = WM_APP + 3;
const WM_FILE_DIALOG: u32 = WM_APP + 4; // wParam 1: test a screenshot, otherwise choose the image
const IMAGE_FILE: &str = "button-image.png";
const AREA: [&str; 4] = ["search_left", "search_top", "search_right", "search_bottom"];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Action { Button(usize, &'static str), Pixel, Center, Page(usize), Switch(usize), Slide(usize, usize), Type(usize), Catch(usize), Reset, Map, Pick, WholeArea, Start, Stop, Minimise, Close, Apps, App(usize), ChooseImage, PasteImage, TestImage, NoImage, RestoreAll, Undo, Ready(usize), Load(usize), Delete(usize), NameBox, SavePreset }

/// What dragging in the small map does: draw a new box from a point, move the box, or move some edges.
#[derive(Clone, Copy)]
enum MapDrag { New(i32, i32), Move(i32, i32, [i32; 4]), Edges([bool; 4]) }

#[derive(Clone, Copy)]
struct Area { x: i32, y: i32, w: i32, h: i32 }
impl Area {
    fn has(&self, x: i32, y: i32) -> bool { x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h }
}

/// Low-resolution drawing surface. Windows draws the text into the same memory.
pub struct Canvas { dc: HDC, bits: *mut u32, font: HGDIOBJ, bold: HGDIOBJ }

impl Canvas {
    fn new() -> Self {
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let mut bi: BITMAPINFO = zeroed();
            bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            (bi.bmiHeader.biWidth, bi.bmiHeader.biHeight) = (W, -H);
            (bi.bmiHeader.biPlanes, bi.bmiHeader.biBitCount) = (1, 32);
            let mut bits = null_mut();
            SelectObject(dc, CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0));
            let face: Vec<u16> = "Verdana\0".encode_utf16().collect();
            let font = |size: i32, weight: u32| CreateFontW(-size, 0, 0, 0, weight as i32, 0, 0, 0, DEFAULT_CHARSET as _, 0, 0, NONANTIALIASED_QUALITY as _, 0, face.as_ptr()) as HGDIOBJ;
            SetBkMode(dc, TRANSPARENT as _);
            Canvas { dc, bits: bits.cast(), font: font(11, 400), bold: font(12, 700) }
        }
    }

    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        unsafe {
            GdiFlush();
            for py in y.max(0)..(y + h).min(H) {
                for px in x.max(0)..(x + w).min(W) { *self.bits.add((py * W + px) as usize) = c; }
            }
        }
    }

    /// A block with notched corners and an ink outline.
    fn block(&mut self, x: i32, y: i32, w: i32, h: i32, fill: u32) {
        self.rect(x + 2, y, w - 4, h, INK);
        self.rect(x, y + 2, w, h - 4, INK);
        self.rect(x + 1, y + 1, w - 2, h - 2, INK);
        self.rect(x + 3, y + 1, w - 6, h - 2, fill);
        self.rect(x + 1, y + 3, w - 2, h - 6, fill);
    }

    fn text(&mut self, s: &str, a: Area, c: u32, bold: bool, flags: u32) {
        let mut t: Vec<u16> = s.encode_utf16().collect();
        let mut r = RECT { left: a.x, top: a.y, right: a.x + a.w, bottom: a.y + a.h };
        unsafe {
            SelectObject(self.dc, if bold { self.bold } else { self.font });
            SetTextColor(self.dc, (c & 0xFF) << 16 | (c & 0xFF00) | c >> 16);
            DrawTextW(self.dc, t.as_mut_ptr(), t.len() as i32, &mut r, flags | DT_NOPREFIX);
        }
    }

    fn line(&mut self, s: &str, x: i32, y: i32, w: i32, h: i32, c: u32, bold: bool, align: u32) {
        self.text(s, Area { x, y, w, h }, c, bold, DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | align);
    }

    /// A barbell: steel bar, filled part in colour, and a weight plate as the handle.
    fn barbell(&mut self, x: i32, y: i32, w: i32, t: f32, c: u32, lit: bool) {
        let knob = x + 4 + ((w - 8) as f32 * t.clamp(0.0, 1.0)) as i32;
        self.rect(x, y - 2, w, 5, INK);
        self.rect(x + 1, y - 1, w - 2, 3, 0x59627E);
        self.rect(x + 1, y - 1, knob - x, 3, c);
        self.rect(x, y - 4, 2, 9, STEEL);
        self.rect(x + w - 2, y - 4, 2, 9, STEEL);
        self.rect(knob - 4, y - 7, 9, 15, INK);
        self.rect(knob - 3, y - 6, 7, 13, if lit { CREAM } else { ORANGE });
        self.rect(knob - 3, y + 5, 7, 2, ORANGE_LO);
        self.rect(knob - 1, y - 1, 3, 3, INK);
    }
}

/// Live picture of the fake monitor. It is kept at the window's real size, so it is sharper than the rest.
struct Preview { dc: HDC, empty: HGDIOBJ, size: (i32, i32), at: Area, monitor: RECT, game_on_it: bool }

impl Preview {
    fn new() -> Self { Preview { dc: unsafe { CreateCompatibleDC(null_mut()) }, empty: null_mut(), size: (0, 0), at: Area { x: 0, y: 0, w: 0, h: 0 }, monitor: unsafe { zeroed() }, game_on_it: false } }

    /// Copies the monitor's picture, shrunk to fit its place in the window.
    fn take(&mut self, monitor: RECT, scale: i32) {
        let (mw, mh) = (monitor.right - monitor.left, monitor.bottom - monitor.top);
        let k = (SCREEN.w as f32 / mw as f32).min(SCREEN.h as f32 / mh as f32);
        let (w, h) = (((mw as f32 * k) as i32).max(1), ((mh as f32 * k) as i32).max(1));
        self.at = Area { x: SCREEN.x + (SCREEN.w - w) / 2, y: SCREEN.y + (SCREEN.h - h) / 2, w, h };
        self.monitor = monitor;
        let size = (w * scale, h * scale);
        unsafe {
            let desktop = GetDC(null_mut());
            if size != self.size {
                let old = SelectObject(self.dc, CreateCompatibleBitmap(desktop, size.0, size.1) as HGDIOBJ);
                if self.empty.is_null() { self.empty = old; } else { DeleteObject(old); }
                self.size = size;
            }
            SetStretchBltMode(self.dc, HALFTONE);
            SetBrushOrgEx(self.dc, 0, 0, null_mut());
            StretchBlt(self.dc, 0, 0, size.0, size.1, desktop, monitor.left, monitor.top, mw, mh, SRCCOPY);
            ReleaseDC(null_mut(), desktop);
        }
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        unsafe {
            if !self.empty.is_null() { DeleteObject(SelectObject(self.dc, self.empty)); }
            DeleteDC(self.dc);
        }
    }
}

/// Slider range. Typing a number can go beyond it.
fn range(name: &str) -> (u32, u32) {
    match name {
        "check_every_ms" => (1, 500),
        "after_press_ms" => (0, 1000),
        "hold_ms" => (0, 200),
        "switch_wait_ms" => (1, 100),
        "refocus_after_idle_s" => (0, 600),
        "min_brightness" | "icon_darkness" => (0, 255),
        "min_size" => (10, 400),
        "max_size" => (50, 1000),
        "box_thickness" => (1, 20),
        "image_size_range" => (0, 50),
        "box_stays_ms" => (0, 5000),
        _ => (0, 100),
    }
}

fn page_name(section: &str) -> String {
    if section.contains("window to search") { return "Search area".into(); }
    let s = section.split(" (").next().unwrap_or(section);
    let s = s.strip_prefix("Detection: ").map_or(s.to_string(), |d| format!("Button {d}"));
    s
}

fn label(name: &str) -> String {
    let s = name.strip_prefix("key_").unwrap_or(name).replace('_', " ");
    let s = if let Some(s) = s.strip_suffix(" ms") { format!("{s} (ms)") } else if let Some(s) = s.strip_suffix(" s") { format!("{s} (sec)") } else { s };
    s[..1].to_uppercase() + &s[1..]
}

fn rgb(text: &str) -> [u32; 3] {
    let v: Vec<u32> = text.split(',').filter_map(|p| p.trim().parse().ok()).collect();
    v.try_into().unwrap_or([0; 3])
}

struct App {
    canvas: Canvas, file: SettingsFile, set: Settings, pages: Vec<&'static str>, page: usize,
    hits: Vec<(Area, Action)>, rows: Vec<(Area, usize)>, mouse: (i32, i32),
    drag: Option<(Action, Area)>, typing: Option<(usize, String)>, catching: Option<usize>, note: String, map_drag: Option<MapDrag>, shade: Option<picker::Shade>, status: Status,
    /// The list of running apps, while it is open, and how far it is scrolled.
    apps: Option<Vec<(String, String)>>, scroll: usize, image: Option<Image>, image_time: Option<std::time::SystemTime>,
    /// Settings before the last reset or preset, for Undo.
    before: Option<Settings>,
    /// Only while the fake monitor's page is open and there is one.
    preview: Option<Preview>, driver: bool,
    own: Vec<String>, naming: Option<String>, delete_asked: Option<String>,
    /// When the message at the bottom appeared; after a while the help text takes over again.
    shown_note: String, note_time: std::time::Instant,
}

const PREVIEW_TIMER: usize = 2;
const PRESETS: &str = "Presets";

fn preview_pixel(pos: i32, span: i32, source: usize) -> usize {
    if span == 1 { return source/2; }
    let n = (span-1) as usize;
    (pos as usize * (source-1) + n/2) / n
}

fn field(i: usize) -> &'static Field { &Settings::FIELDS[i] }

impl App {
    fn new() -> Self {
        let (file, set) = SettingsFile::open();
        let mut pages: Vec<&str> = Vec::new();
        for f in Settings::FIELDS { if !pages.contains(&f.section) { pages.push(f.section); } }
        pages.insert(0, PRESETS);
        let mut app = App { canvas: Canvas::new(), file, set, pages, page: 0, hits: vec![], rows: vec![], mouse: (-1, -1), drag: None, typing: None, catching: None, note: String::new(), map_drag: None, shade: None, status: control::status(), apps: None, scroll: 0, image: None, image_time: None, before: None, preview: None, driver: display::installed(), own: vec![], naming: None, delete_asked: None, shown_note: String::new(), note_time: std::time::Instant::now() };
        app.own = app.presets().names();
        app.refresh_image();
        app
    }

    /// Takes over edits made elsewhere (the clicker's shortcuts, or a text editor).
    fn sync(&mut self) -> bool {
        if self.drag.is_some() { return false; }
        match self.file.changed() { Some(s) => { self.set = s; true } None => false }
    }

    fn presets(&self) -> presets::Own { presets::Own::new(self.file.folder()) }

    /// Changes many settings at once, with the option to undo it.
    fn change_all(&mut self, note: &str, edit: impl FnOnce(&mut Settings)) {
        self.sync();
        let old = self.set.clone();
        edit(&mut self.set);
        if self.set == old { self.note = "Nothing to change, it is already set that way.".into(); return; }
        self.file.save(&self.set);
        self.refresh_image();
        self.before = Some(old);
        self.note = format!("{note} Undo brings the old settings back.");
    }

    /// Double-click: back to the recommended value, or the default if there is none.
    fn restore(&mut self, i: usize) {
        let (name, value) = (field(i).name, presets::restore_value(field(i).name));
        let kind = if presets::recommended(name).is_some() { "recommended" } else { "default" };
        if field(i).kind == Kind::Key {
            if let Some(o) = Settings::FIELDS.iter().find(|o| matches!(o.kind, Kind::Key | Kind::Press) && o.name != name && self.set.get(o.name) == value) {
                self.note = format!("The default, {value}, is already used for \"{}\".", label(o.name));
                return;
            }
        }
        self.change(i, &value);
        self.refresh_image();
        self.note = format!("{} is back to the {kind} value: {value}.", label(name));
    }

    fn save_preset(&mut self) {
        let typed = presets::clean_name(&self.naming.take().unwrap_or_default());
        let name = if typed.is_empty() { (1..).map(|n| format!("Preset {n}")).find(|n| !self.own.contains(n)).unwrap() } else { typed };
        self.sync();
        let new = !self.own.iter().any(|n| n.eq_ignore_ascii_case(&name));
        self.note = match self.presets().save(&name, &self.set) {
            Ok(()) => format!("{} preset \"{name}\" with the current settings.", if new { "Saved" } else { "Updated" }),
            Err(e) => format!("Could not save the preset: {e}"),
        };
        self.own = self.presets().names();
    }

    fn change(&mut self, i: usize, value: &str) {
        self.sync();
        self.before = None;
        if self.set.set(field(i).name, value) {
            self.file.save(&self.set);
            self.note = format!("Saved: {} = {}", label(field(i).name), self.set.get(field(i).name));
        } else {
            self.note = format!("\"{value}\" does not work here. Nothing was changed.");
        }
    }

    /// Loads the preview again if the picture has changed. True if it did.
    fn refresh_image(&mut self) -> bool {
        let time = self.file.picture_time(&self.set);
        if time == self.image_time { return false; }
        self.image_time = time;
        self.image = Image::load(&self.file.folder().join(&self.set.image));
        true
    }

    fn set_image(&mut self, name: &str) {
        self.sync();
        self.set.click_pixel = Default::default();
        self.set.image = name.into();
        self.before = None;
        self.file.save(&self.set);
    }

    fn move_pixel(&mut self, vk: u16) {
        let Some(img) = self.image.as_ref() else { return };
        let (mut x,mut y) = self.set.click_pixel.at((img.w,img.h));
        match vk {
            VK_LEFT => x = x.saturating_sub(1),
            VK_RIGHT => x = (x+1).min(img.w-1),
            VK_UP => y = y.saturating_sub(1),
            VK_DOWN => y = (y+1).min(img.h-1),
            _ => return,
        }
        self.change_named("click_pixel", &format!("{x},{y}"));
    }

    fn use_image(&mut self, img: Option<Image>) {
        self.page = self.pages.iter().position(|p| page_name(p) == "Image").unwrap_or(0);
        let Some(img) = img else { self.note = "That is not a picture this program can read.".into(); return };
        if let Err(e) = template::Template::new(&img, self.set.image_round, self.set.image_size_range) { self.note = e; return; }
        if !img.save_png(&self.file.folder().join(IMAGE_FILE)) { self.note = "Could not save the picture next to the program.".into(); return; }
        self.set_image(IMAGE_FILE);
        self.image_time = None;
        self.refresh_image();
        self.note = if img.w > 500 || img.h > 500 { "Saved, but this looks like a whole screenshot. Cut out only the button for good results.".into() }
            else { format!("Saved. Now looking for this picture ({} x {}).", img.w, img.h) };
    }

    fn change_named(&mut self, name: &str, value: &str) {
        if let Some(i) = Settings::FIELDS.iter().position(|f| f.name == name) { self.change(i, value); }
    }

    fn on_area_page(&self) -> bool { page_name(self.pages[self.page]) == "Search area" }

    fn on_monitor_page(&self) -> bool { self.pages[self.page] == "Fake monitor" }

    /// Takes a new picture of the fake monitor. True if the window has to be drawn again.
    fn refresh_preview(&mut self) -> bool {
        unsafe {
            let hwnd = WINDOW.load(Relaxed) as HWND;
            let wanted = self.on_monitor_page() && self.set.fake_monitor && self.status != Status::Stopped && IsIconic(hwnd) == 0;
            let areas = if wanted { display::areas() } else { vec![] };
            let game = if areas.is_empty() { null_mut() } else { game::find_game(&self.set.game_exe) };
            let mut r: RECT = zeroed();
            let there = !game.is_null() && IsIconic(game) == 0 && GetWindowRect(game, &mut r) != 0;
            let (x, y) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
            let with_game = areas.iter().find(|a| there && x >= a.left && x < a.right && y >= a.top && y < a.bottom);
            let Some(&monitor) = with_game.or(areas.last()) else { return self.preview.take().is_some() };
            let p = self.preview.get_or_insert_with(Preview::new);
            p.game_on_it = with_game.is_some();
            p.take(monitor, placement(hwnd).2);
            true
        }
    }

    /// What to show in place of the picture while there is none.
    fn no_preview(&self) -> String {
        if !self.driver { return "The driver is missing. Run this in a terminal:\nwinget install Parsec.ParsecVDD".into(); }
        if !self.set.fake_monitor { return "The fake monitor is off.\nTurn it on above, then press Start.".into(); }
        match self.status {
            Status::Stopped => "The clicker is stopped.\nPress Start to see the fake monitor here.".into(),
            Status::Paused => "The clicker is paused.\nPress Resume to see the fake monitor here.".into(),
            Status::Running if game::find_game(&self.set.game_exe).is_null() => format!("Waiting for the game to open:\n{}", self.set.game_exe),
            Status::Running => "Setting up the fake monitor...\nIf this stays, look in log.txt.".into(),
        }
    }

    fn area(&self) -> [i32; 4] { AREA.map(|n| self.set.get(n).parse::<i32>().unwrap_or(0).clamp(0, 100)) }

    fn set_area(&mut self, a: [i32; 4]) { for (n, v) in AREA.iter().zip(a) { self.set.set(n, &v.to_string()); } }

    fn save_area(&mut self, a: [i32; 4]) {
        self.sync();
        self.set_area(a);
        self.file.save(&self.set);
        self.note = format!("Saved: searching {}% x {}% of the game window.", a[2] - a[0], a[3] - a[1]);
    }

    /// Mouse position in the map as percent.
    fn map_point(x: i32, y: i32, a: Area) -> (i32, i32) {
        (((x - a.x) * 100 / a.w).clamp(0, 100), ((y - a.y) * 100 / a.h).clamp(0, 100))
    }

    fn map_down(&mut self, x: i32, y: i32, a: Area) {
        let (px, py) = Self::map_point(x, y, a);
        let [l, t, r, b] = self.area();
        let near = |p: i32, q: i32| (p - q).abs() <= 4;
        let (in_x, in_y) = (px >= l - 4 && px <= r + 4, py >= t - 4 && py <= b + 4);
        let edges = [near(px, l) && in_y, near(py, t) && in_x, near(px, r) && in_y, near(py, b) && in_x];
        self.map_drag = Some(if edges.contains(&true) {
            // Never grab two opposite edges of a tiny box at once.
            MapDrag::Edges([edges[0] && !edges[2], edges[1] && !edges[3], edges[2], edges[3]])
        } else if px > l && px < r && py > t && py < b && [l, t, r, b] != [0, 0, 100, 100] {
            MapDrag::Move(px, py, [l, t, r, b])
        } else {
            MapDrag::New(px, py)
        });
    }

    fn map_move(&mut self, x: i32, y: i32) {
        let (Some(d), Some((Action::Map, a))) = (self.map_drag, self.drag) else { return };
        let (px, py) = Self::map_point(x, y, a);
        const MIN: i32 = 3;
        let [l, t, r, b] = self.area();
        self.set_area(match d {
            MapDrag::New(sx, sy) => {
                if (px - sx).abs() < MIN || (py - sy).abs() < MIN { return; }
                [px.min(sx), py.min(sy), px.max(sx), py.max(sy)]
            }
            MapDrag::Move(sx, sy, o) => {
                let (dx, dy) = ((px - sx).clamp(-o[0], 100 - o[2]), (py - sy).clamp(-o[1], 100 - o[3]));
                [o[0] + dx, o[1] + dy, o[2] + dx, o[3] + dy]
            }
            MapDrag::Edges(e) => [
                if e[0] { px.min(r - MIN).max(0) } else { l }, if e[1] { py.min(b - MIN).max(0) } else { t },
                if e[2] { px.max(l + MIN).min(100) } else { r }, if e[3] { py.max(t + MIN).min(100) } else { b },
            ],
        });
    }

    /// Shows the searched part on the real screen while its page is open.
    fn update_shade(&mut self, hwnd: HWND) {
        unsafe {
            let front = GetForegroundWindow();
            let found = game::find_game(&self.set.game_exe);
            let game = if !found.is_null() && IsIconic(found) == 0 { game::game_area(found) } else { None };
            let wanted = self.set.show_search_area && self.on_area_page() && !picker::active()
                && (front == hwnd || (game.is_some() && front == found));
            let area = game.unwrap_or_else(picker::whole_screen);
            let searched = game::search_area(area, &self.set);
            match (wanted, searched) {
                (true, Some(s)) => {
                    // Keep this window readable while it is being used.
                    let mut own: RECT = zeroed();
                    GetWindowRect(hwnd, &mut own);
                    self.shade.get_or_insert_with(|| picker::Shade::new(true)).show(area, s, (front == hwnd).then_some(own));
                }
                _ => if let Some(s) = &mut self.shade { s.hide(); },
            }
        }
    }

    fn paste(&mut self) {
        let img = unsafe {
            if OpenClipboard(null_mut()) == 0 { return; }
            let (file, bitmap) = (GetClipboardData(CF_HDROP as u32), GetClipboardData(CF_BITMAP as u32));
            let img = if !file.is_null() { dropped_file(file as HDROP).map(|p| Image::load(p.as_ref())) } else if !bitmap.is_null() { Some(Image::from_hbitmap(bitmap as HBITMAP)) } else { None };
            CloseClipboard();
            img
        };
        match img {
            Some(img) => self.use_image(img),
            None => self.note = "There is no picture to paste. Press Win+Shift+S and cut out the button first.".into(),
        }
    }

    fn finish_typing(&mut self) {
        if let Some((i, text)) = self.typing.take() {
            if text.trim() != self.set.get(field(i).name) { self.change(i, &text); }
        }
    }

    fn slide(&mut self, x: i32) {
        let Some((Action::Slide(i, channel), a)) = self.drag else { return };
        let t = ((x - a.x - 4) as f32 / (a.w - 8) as f32).clamp(0.0, 1.0);
        let f = field(i);
        let value = if f.kind == Kind::Color {
            let mut c = rgb(&self.set.get(f.name));
            c[channel] = (t * 255.0).round() as u32;
            format!("{}, {}, {}", c[0], c[1], c[2])
        } else {
            let (lo, hi) = range(f.name);
            (lo + (t * (hi - lo) as f32).round() as u32).to_string()
        };
        self.set.set(f.name, &value);
    }

    /// Double-click on a setting. A switch flips on every click, so only its name restores it.
    fn double(&mut self, x: i32, y: i32) {
        let row = if self.apps.is_some() { None } else { self.rows.iter().find(|(a, _)| a.has(x, y)).map(|r| r.1) };
        let on = self.hits.iter().rev().find(|(a, _)| a.has(x, y)).map(|h| h.1);
        match (row, on) {
            (Some(i), None | Some(Action::Slide(..) | Action::Type(_) | Action::Catch(_))) => {
                self.typing = None;
                self.naming = None;
                stop_catching(self);
                self.restore(i);
            }
            _ => self.down(x, y),
        }
    }

    fn down(&mut self, x: i32, y: i32) {
        self.finish_typing();
        stop_catching(self);
        self.note.clear();
        let hit = self.hits.iter().rev().find(|(a, _)| a.has(x, y)).copied();
        if let Some(list) = self.apps.take() {
            if let Some((_, Action::App(n))) = hit { self.change_named("game_exe", &list[n].0); }
            return;
        }
        let asked = self.delete_asked.take();
        let naming = self.naming.take();
        let Some((a, action)) = hit else { return };
        match action {
            Action::Button(i, name) => self.change(i, name),
            Action::Center => self.change_named("click_pixel", "center"),
            Action::Pixel => if let Some(img) = &self.image {
                let px = preview_pixel(x-a.x, a.w, img.w);
                let py = preview_pixel(y-a.y, a.h, img.h);
                self.change_named("click_pixel", &format!("{px},{py}"));
                self.note = "Use the arrow keys to move the target one pixel at a time.".into();
            },
            Action::Page(p) => {
                self.page = p;
                self.scroll = 0;
                self.own = self.presets().names();
                if self.on_monitor_page() { self.driver = display::installed(); }
                self.refresh_preview();
            }
            Action::Switch(i) => {
                let on = self.set.get(field(i).name) == "on";
                self.change(i, if on { "off" } else { "on" });
                if field(i).name == "fake_monitor" && !on {
                    self.note = if display::installed() { "The game moves to the fake monitor while the clicker runs. Pause or stop to get it back.".into() } else { display::HOW_TO_INSTALL.into() };
                }
            }
            Action::Slide(..) => {
                self.sync();
                self.drag = Some((action, a));
                self.slide(x);
            }
            Action::Map => {
                self.sync();
                self.drag = Some((action, a));
                self.map_down(x, y, a);
            }
            Action::Pick => unsafe { PostMessageW(WINDOW.load(Relaxed) as HWND, WM_START_PICK, 0, 0); },
            Action::Minimise => unsafe { PostMessageW(WINDOW.load(Relaxed) as HWND, WM_SYSCOMMAND, SC_MINIMIZE as usize, 0); },
            Action::Close => unsafe { PostMessageW(WINDOW.load(Relaxed) as HWND, WM_CLOSE, 0, 0); },
            Action::Apps => (self.apps, self.scroll) = (Some(game::running_apps()), 0),
            Action::App(_) => {}
            Action::ChooseImage | Action::TestImage => unsafe { PostMessageW(WINDOW.load(Relaxed) as HWND, WM_FILE_DIALOG, (action == Action::TestImage) as usize, 0); },
            Action::PasteImage => self.paste(),
            Action::NoImage => {
                self.set_image("none");
                self.refresh_image();
                self.note = "Now looking for the orange button again.".into();
            }
            Action::Start => if let Err(e) = control::start() { self.note = e },
            Action::Stop => { control::stop(); }
            Action::WholeArea => self.save_area([0, 0, 100, 100]),
            Action::Type(i) => self.typing = Some((i, self.set.get(field(i).name))),
            Action::Catch(i) => {
                self.catching = Some(i);
                start_catching();
            }
            Action::Reset => {
                let section = self.pages[self.page];
                self.change_all("This page is back to its defaults.", |s| {
                    let default = Settings::default();
                    for f in Settings::FIELDS.iter().filter(|f| f.section == section) { s.set(f.name, &default.get(f.name)); }
                });
            }
            Action::RestoreAll => self.change_all("All settings are back to their defaults.", |s| *s = Settings::default()),
            Action::Undo => if let Some(old) = self.before.take() {
                self.sync();
                self.set = old;
                self.file.save(&self.set);
                self.refresh_image();
                self.note = "The settings are back to how they were.".into();
            },
            Action::Ready(n) => {
                let p = &presets::READY_MADE[n];
                self.change_all(&format!("Using \"{}\".", p.name), |s| p.apply(s));
                if self.set.fake_monitor && !display::installed() { self.note = display::HOW_TO_INSTALL.into(); }
            }
            Action::Load(n) => {
                let (name, own, mut result) = (self.own[n].clone(), self.presets(), Ok(()));
                self.change_all(&format!("Using \"{name}\"."), |s| result = own.load(&name, s));
                if let Err(e) = result { self.note = format!("Could not load the preset: {e}"); }
            }
            Action::Delete(n) => {
                let name = self.own[n].clone();
                if asked.as_ref() == Some(&name) {
                    self.note = match self.presets().delete(&name, &self.set) { Ok(()) => format!("Deleted \"{name}\"."), Err(e) => format!("Could not delete it: {e}") };
                    self.own = self.presets().names();
                } else {
                    self.note = format!("Click x again to delete \"{name}\". This cannot be undone.");
                    self.delete_asked = Some(name);
                }
            }
            Action::NameBox => self.naming = Some(naming.unwrap_or_default()),
            Action::SavePreset => {
                self.naming = naming;
                self.save_preset();
            }
        }
    }

    fn up(&mut self) {
        match self.drag.take() {
            Some((Action::Slide(i, _), _)) => {
                let v = self.set.get(field(i).name);
                self.change(i, &v);
            }
            Some((Action::Map, _)) => {
                self.map_drag = None;
                let a = self.area();
                self.save_area(a);
            }
            _ => {}
        }
    }

    fn caught(&mut self, mods: u32, vk: u32) {
        let Some(i) = self.catching.take() else { return };
        if vk == VK_ESCAPE as u32 { return; }
        let name = Key { mods, vk }.to_string();
        if field(i).kind == Kind::Press && mods != 0 {
            self.note = "Choose one key without modifiers.".into();
        } else if name.ends_with('?') {
            self.note = "That key cannot be used. Try F1-F24, a letter, a number, or Insert.".into();
        } else if let Some(f) = Settings::FIELDS.iter().find(|f| matches!(f.kind, Kind::Key | Kind::Press) && f.name != field(i).name && self.set.get(f.name) == name) {
            self.note = format!("{name} is already used for \"{}\".", label(f.name));
        } else {
            self.change(i, &name);
        }
    }

    fn draw(&mut self) {
        let (mx, my) = self.mouse;
        let (area_page, [al, at, ar, ab]) = (self.on_area_page(), self.area());
        let no_preview = if self.on_monitor_page() && self.preview.is_none() { self.no_preview() } else { String::new() };
        let monitor_page = self.on_monitor_page();
        let c = &mut self.canvas;
        self.hits.clear();
        self.rows.clear();
        // Rubber gym mat.
        c.rect(0, 0, W, H, MAT);
        for y in 0..H / 8 + 1 { for x in 0..W / 16 + 1 {
            let (sx, sy) = (x * 16 + (y % 2) * 8, y * 8);
            c.rect(sx, sy + 1, 4, 1, MAT_STUD);
            c.rect(sx + 1, sy, 2, 3, MAT_STUD);
        } }
        // The duck.
        const DUCK: [&str; 12] = [
            ".......OOOO.....", "......OOOOOO....", "......OOKOOO....", "......OOOOOYYY..", "......OOOOOYY...", "O......OOOO.....",
            "OO...OOOOOO.....", "OOOOOOOOOOOO....", "OOOOLLLLOOOO....", ".OOOOLLLOOOO....", ".OOOOOOOOOO.....", "..DDDDDDDD......",
        ];
        for (y, row) in DUCK.iter().enumerate() { for (x, p) in row.bytes().enumerate() {
            let col = match p { b'O' => ORANGE, b'K' => INK, b'Y' => 0xFFD23E, b'L' => 0xFFB066, b'D' => ORANGE_LO, _ => continue };
            c.rect(10 + x as i32 * 2, 7 + y as i32 * 2, 2, 2, col);
        } }
        c.line("OrangeDuck Image Clicker", 44, 8, 184, 24, CREAM, true, DT_LEFT);
        for (x, text, action) in [(464, "_", Action::Minimise), (489, "x", Action::Close)] {
            let a = Area { x, y: 9, w: 21, h: 23 };
            c.block(a.x, a.y, a.w, a.h, if !a.has(mx, my) { PANEL } else if action == Action::Close { 0xE8505B } else { PANEL_HI });
            c.line(text, a.x + 1, a.y - 2, a.w, a.h, CREAM, true, DT_CENTER);
            self.hits.push((a, action));
        }
        let (status, color) = match self.status { Status::Running => ("Running", GREEN), Status::Paused => ("Paused", ORANGE), Status::Stopped => ("Stopped", DIM) };
        c.rect(232, 16, 8, 8, color);
        c.line(status, 245, 8, 60, 24, color, true, DT_LEFT);
        // The button that does nothing right now is dimmed.
        for (x, text, action, useful) in [(310, if self.status == Status::Paused { "Resume" } else { "Start" }, Action::Start, self.status != Status::Running), (378, "Stop", Action::Stop, self.status != Status::Stopped)] {
            let a = Area { x, y: 9, w: 64, h: 23 };
            let fill = match (useful, action) { (false, _) => PANEL, (_, Action::Start) => GREEN, _ => 0xE8505B };
            c.block(a.x, a.y, a.w, a.h, if useful && a.has(mx, my) { CREAM } else { fill });
            c.line(text, a.x, a.y, a.w, a.h, if useful { INK } else { DIM }, true, DT_CENTER);
            if useful { self.hits.push((a, action)); }
        }

        for (p, section) in self.pages.iter().enumerate() {
            let a = Area { x: 10, y: 38 + p as i32 * 21, w: SIDE - 4, h: 20 };
            let (open, hot) = (p == self.page, a.has(mx, my));
            c.block(a.x, a.y, a.w, a.h, if open { ORANGE } else if hot { PANEL_HI } else { PANEL });
            c.line(&page_name(section), a.x + 9, a.y, a.w - 12, a.h, if open { INK } else { CREAM }, open, DT_LEFT);
            self.hits.push((a, Action::Page(p)));
        }

        c.block(SIDE + 12, 38, W - SIDE - 22, 224, PANEL);
        let mut y = 44;
        if page_name(self.pages[self.page]) == "Image" {
            let m = Area { x: LEFT, y: 50, w: 150, h: 100 };
            c.block(m.x - 3, m.y - 3, m.w + 6, m.h + 6, MAT);
            if let Some(i) = &self.image {
                // Sample the same source pixels that a click will select.
                let k = (m.w as f32 / i.w as f32).min(m.h as f32 / i.h as f32);
                let (w, h) = (((i.w as f32 * k) as i32).max(1), ((i.h as f32 * k) as i32).max(1));
                let a = Area { x: m.x+(m.w-w)/2, y: m.y+(m.h-h)/2, w,h };
                for py in 0..h { for px in 0..w {
                    let p = i.px[preview_pixel(py,h,i.h)*i.w + preview_pixel(px,w,i.w)];
                    if p >> 24 >= 128 { c.rect(a.x+px, a.y+py, 1, 1, p & 0xFFFFFF); }
                } }
                self.hits.push((a, Action::Pixel));
                let (px,py) = self.set.click_pixel.at((i.w,i.h));
                let mark = |v: usize, size: usize, span: i32| ((v*(span-1) as usize + (size-1)/2)/(size-1).max(1)) as i32;
                let (x,y) = (a.x+mark(px,i.w,w), a.y+mark(py,i.h,h));
                for (d,color) in [(1,INK),(0,GREEN)] {
                    for sign in [-1,1] {
                        c.rect(x+sign*4-1-d,y-d,3+2*d,1+2*d,color);
                        c.rect(x-d,y+sign*4-1-d,1+2*d,3+2*d,color);
                    }
                }
                c.line(&format!("Pixel {px}, {py}"), LEFT, 154, 150, 20, GREEN, true, DT_CENTER);
                c.line("Click image to aim", CTRL, 154, 137, 20, DIM, false, DT_CENTER);
                let center = Area { x: RIGHT-62, y: 155, w: 62, h: 18 };
                c.block(center.x, center.y, center.w, center.h, if center.has(mx,my) { CREAM } else { STEEL });
                c.line("Center", center.x, center.y, center.w, center.h, INK, true, DT_CENTER);
                self.hits.push((center, Action::Center));
            } else {
                let none = self.set.image.eq_ignore_ascii_case("none");
                c.text(if none { "No picture.\nLooking for the\norange button." } else { "The picture file\nis missing." }, Area { x: m.x, y: m.y + 28, w: m.w, h: 60 }, DIM, false, DT_CENTER);
            }
            let used = self.image.is_some();
            for (i, (text, action, main)) in [("Choose picture", Action::ChooseImage, true), ("Paste (Ctrl+V)", Action::PasteImage, false), ("Test on a screenshot", Action::TestImage, false), ("Remove picture", Action::NoImage, false)].into_iter().enumerate() {
                if action == Action::NoImage && !used { continue; }
                let a = Area { x: CTRL + 10, y: 47 + i as i32 * 27, w: RIGHT - CTRL - 10, h: 25 };
                let hot = a.has(mx, my);
                c.block(a.x, a.y, a.w, a.h, if main { if hot { CREAM } else { ORANGE } } else if hot { PANEL_HI } else { MAT });
                c.line(text, a.x, a.y, a.w, a.h, if main { INK } else { CREAM }, true, DT_CENTER);
                self.hits.push((a, action));
            }
            y = 175;
        }
        for (i, f) in Settings::FIELDS.iter().enumerate().filter(|(_, f)| f.section == self.pages[self.page] && !matches!(f.name, "image" | "click_pixel")) {
            let value = self.set.get(f.name);
            let h = if f.kind == Kind::Color { 48 } else if area_page { 20 } else { 28 };
            let row = Area { x: SIDE + 14, y, w: W - SIDE - 26, h };
            if row.has(mx, my) { c.rect(row.x, y, row.w, h, PANEL_HI); }
            self.rows.push((row, i));
            // Controls are drawn for 28 pixel rows; shorter rows keep them centred.
            let (next, y0) = (y + h + if area_page { 1 } else { 2 }, y);
            y = if area_page { y0 - 4 } else { y0 };
            c.line(&label(f.name), LEFT, y, CTRL - LEFT - 6, 28, CREAM, false, DT_LEFT);
            let mid = y + 14;
            let typed = self.typing.as_ref().filter(|(t, _)| *t == i).map(|(_, s)| format!("{s}_"));
            match f.kind {
                Kind::Press => {
                    let keyboard = matches!(self.set.on_find, settings::Press::Keyboard(_));
                    let clash = keyboard && Settings::FIELDS.iter().any(|o| o.kind == Kind::Key && self.set.get(o.name) == value);
                    for (offset,width,name) in [(0,40,"Left"),(43,44,"Right"),(90,52,"Middle"),(145,55,"Key")] {
                        let a = Area { x: CTRL+offset, y: y+3, w: width, h: 22 };
                        let key = name == "Key";
                        let active = if key { keyboard } else { name == value };
                        let title = if key && self.catching == Some(i) { "..." } else if active {
                            match value.as_str() { "PageDown" => "PgDn", "ScrollLock" => "ScrLk", _ => &value }
                        } else { name };
                        let fill = if key && clash { 0xE8505B } else if active { ORANGE } else if a.has(mx,my) { CREAM } else { STEEL };
                        c.block(a.x,a.y,a.w,a.h,fill);
                        c.line(title,a.x,a.y,a.w,a.h,INK,true,DT_CENTER);
                        self.hits.push((a, if key { Action::Catch(i) } else { Action::Button(i,name) }));
                    }
                }
                Kind::Switch => {
                    let on = value == "on";
                    let a = Area { x: RIGHT - 44, y: y + 5, w: 44, h: 18 };
                    c.block(a.x, a.y, a.w, a.h, if on { GREEN } else { 0x59627E });
                    let k = if on { a.x + 25 } else { a.x + 3 };
                    c.rect(k, a.y + 3, 16, 12, INK);
                    c.rect(k + 1, a.y + 4, 14, 10, CREAM);
                    c.rect(k + 5, a.y + 6, 1, 6, DIM);
                    c.rect(k + 9, a.y + 6, 1, 6, DIM);
                    c.line(if on { "On" } else { "Off" }, a.x - 40, y, 32, 28, if on { GREEN } else { DIM }, false, DT_RIGHT);
                    self.hits.push((a, Action::Switch(i)));
                }
                Kind::Number => {
                    let (lo, hi) = range(f.name);
                    let n: u32 = value.parse().unwrap_or(0);
                    let a = Area { x: CTRL, y: y + 4, w: 142, h: 20 };
                    c.barbell(a.x, mid, a.w, (n as f32 - lo as f32) / (hi - lo) as f32, ORANGE, a.has(mx, my));
                    if let Some(r) = presets::recommended(f.name).and_then(|r| r.parse::<u32>().ok()) {
                        let x = a.x + 4 + ((a.w - 8) as f32 * (r as f32 - lo as f32) / (hi - lo) as f32) as i32;
                        for i in 0..3 { c.rect(x - i, mid + 9 + i, 1 + 2 * i, 1, GREEN); }
                    }
                    self.hits.push((a, Action::Slide(i, 0)));
                    let b = Area { x: RIGHT - 48, y: y + 5, w: 48, h: 18 };
                    c.block(b.x, b.y, b.w, b.h, if typed.is_some() { CREAM } else { MAT });
                    c.line(typed.as_ref().unwrap_or(&value), b.x + 4, b.y, b.w - 8, b.h, if typed.is_some() { INK } else { CREAM }, false, DT_CENTER);
                    self.hits.push((b, Action::Type(i)));
                }
                Kind::Text => {
                    // Program name: type it, or choose from the running apps.
                    let choose = Area { x: RIGHT - 58, y: y + 4, w: 58, h: 20 };
                    c.block(choose.x, choose.y, choose.w, choose.h, if choose.has(mx, my) { CREAM } else { ORANGE });
                    c.line("Apps", choose.x + 8, choose.y, 34, choose.h, INK, true, DT_LEFT);
                    for i in 0..4 { c.rect(choose.x + 42 + i, choose.y + 8 + i, 8 - 2 * i, 1, INK); }
                    self.hits.push((choose, Action::Apps));
                    let b = Area { x: CTRL - 44, y: y + 4, w: RIGHT - CTRL - 18, h: 20 };
                    c.block(b.x, b.y, b.w, b.h, if typed.is_some() { CREAM } else { MAT });
                    c.line(typed.as_ref().unwrap_or(&value), b.x + 6, b.y, b.w - 12, b.h, if typed.is_some() { INK } else { CREAM }, false, DT_LEFT);
                    self.hits.push((b, Action::Type(i)));
                }
                Kind::Key => {
                    let b = Area { x: RIGHT - 130, y: y + 3, w: 130, h: 22 };
                    let wait = self.catching == Some(i);
                    let clash = Settings::FIELDS.iter().any(|o| matches!(o.kind, Kind::Key | Kind::Press) && o.name != f.name && self.set.get(o.name) == value);
                    c.block(b.x, b.y, b.w, b.h, if wait { ORANGE } else if clash { 0xE8505B } else if b.has(mx, my) { CREAM } else { STEEL });
                    c.rect(b.x + 3, b.y + b.h - 4, b.w - 6, 3, if wait { ORANGE_LO } else { 0x7A849C });
                    c.line(if wait { "press a key..." } else { &value }, b.x + 4, b.y, b.w - 8, b.h - 3, INK, true, DT_CENTER);
                    self.hits.push((b, Action::Catch(i)));
                }
                Kind::Color => {
                    let v = rgb(&value);
                    c.block(LEFT, y + 25, 60, 18, v[0] << 16 | v[1] << 8 | v[2]);
                    for (ch, col) in [0xE8505B, GREEN, 0x5B8DEF].into_iter().enumerate() {
                        let a = Area { x: CTRL, y: y + 1 + ch as i32 * 15, w: 142, h: 15 };
                        c.barbell(a.x, a.y + 7, a.w, v[ch] as f32 / 255.0, col, a.has(mx, my));
                        c.line(&v[ch].to_string(), RIGHT - 48, a.y, 40, 15, CREAM, false, DT_RIGHT);
                        self.hits.push((a, Action::Slide(i, ch)));
                    }
                }
            }
            y = next;
        }
        if monitor_page {
            let line = |c: &mut Canvas, text: &str, color: u32| c.line(text, LEFT, 239, RIGHT - LEFT, 20, color, false, DT_CENTER);
            if let Some(p) = &self.preview {
                // The picture itself is painted over this frame, at full sharpness.
                c.block(p.at.x - 3, p.at.y - 3, p.at.w + 6, p.at.h + 6, if p.game_on_it { GREEN } else { ORANGE });
                let size = format!("{} x {}", p.monitor.right - p.monitor.left, p.monitor.bottom - p.monitor.top);
                if p.game_on_it { line(c, &format!("Working: the game is on it ({size})"), GREEN); }
                else if self.status == Status::Paused { line(c, "Paused: the game is on your normal screen", ORANGE); }
                else { line(c, &format!("The monitor works ({size}), but the game is not on it"), ORANGE); }
            } else {
                let m = Area { x: LEFT + 37, y: SCREEN.y, w: 280, h: SCREEN.h };
                c.block(m.x - 3, m.y - 3, m.w + 6, m.h + 6, MAT);
                c.text(&no_preview, Area { y: m.y + 62, h: 60, ..m }, DIM, false, DT_CENTER);
            }
        }
        let mut preset_help = None;
        if self.pages[self.page] == PRESETS {
            c.line("Ready-made", LEFT, 42, 160, 20, DIM, true, DT_LEFT);
            for (n, p) in presets::READY_MADE.iter().enumerate() {
                let a = Area { x: LEFT, y: 64 + n as i32 * 30, w: 160, h: 26 };
                let (on, hot) = (p.active(&self.set), a.has(mx, my));
                c.block(a.x, a.y, a.w, a.h, if on { ORANGE } else if hot { PANEL_HI } else { MAT });
                c.line(p.name, a.x, a.y, a.w, a.h, if on { INK } else { CREAM }, true, DT_CENTER);
                if hot { preset_help = Some(p.help.to_string()); }
                self.hits.push((a, Action::Ready(n)));
            }
            const SHOWN: usize = 5;
            let (x, w) = (LEFT + 178, RIGHT - LEFT - 178);
            c.line("My presets", x, 42, w, 20, DIM, true, DT_LEFT);
            self.scroll = self.scroll.min(self.own.len().saturating_sub(SHOWN));
            if self.own.is_empty() { c.text("None yet. Type a name\nbelow and click Save to\nkeep the current settings.", Area { x, y: 70, w, h: 60 }, DIM, false, 0); }
            for (row, (n, name)) in self.own.iter().enumerate().skip(self.scroll).take(SHOWN).enumerate() {
                let a = Area { x, y: 64 + row as i32 * 30, w: w - 30, h: 26 };
                let hot = a.has(mx, my);
                c.block(a.x, a.y, a.w, a.h, if hot { PANEL_HI } else { MAT });
                c.line(name, a.x + 8, a.y, a.w - 16, a.h, CREAM, false, DT_LEFT);
                if hot { preset_help = Some(format!("Load \"{name}\". Shortcuts stay as they are.")); }
                self.hits.push((a, Action::Load(n)));
                let d = Area { x: x + w - 26, y: a.y, w: 26, h: 26 };
                let asked = self.delete_asked.as_ref() == Some(name);
                c.block(d.x, d.y, d.w, d.h, if asked || d.has(mx, my) { 0xE8505B } else { MAT });
                c.line("x", d.x, d.y - 2, d.w, d.h, CREAM, true, DT_CENTER);
                self.hits.push((d, Action::Delete(n)));
            }
            let hidden = self.own.len().saturating_sub(SHOWN);
            if hidden > 0 { c.line(&format!("scroll: {hidden} more"), x + 80, 42, w - 80, 20, DIM, false, DT_RIGHT); }
            let b = Area { x, y: 224, w: w - 56, h: 26 };
            c.block(b.x, b.y, b.w, b.h, if self.naming.is_some() { CREAM } else { MAT });
            match &self.naming {
                Some(t) => c.line(&format!("{t}_"), b.x + 6, b.y, b.w - 12, b.h, INK, false, DT_LEFT),
                None => c.line("name...", b.x + 6, b.y, b.w - 12, b.h, DIM, false, DT_LEFT),
            }
            self.hits.push((b, Action::NameBox));
            let s = Area { x: x + w - 52, y: 224, w: 52, h: 26 };
            c.block(s.x, s.y, s.w, s.h, if s.has(mx, my) { CREAM } else { GREEN });
            c.line("Save", s.x, s.y, s.w, s.h, INK, true, DT_CENTER);
            self.hits.push((s, Action::SavePreset));
        }

        // The list of running apps covers the page while it is open.
        if let Some(list) = &self.apps {
            const ROWS: usize = 9;
            let (x, w) = (SIDE + 16, W - SIDE - 30);
            c.block(SIDE + 12, 38, W - SIDE - 22, 224, INK);
            self.scroll = self.scroll.min(list.len().saturating_sub(ROWS));
            for (row, (n, (exe, title))) in list.iter().enumerate().skip(self.scroll).take(ROWS).enumerate() {
                let a = Area { x, y: 43 + row as i32 * 24, w: w - 8, h: 22 };
                let current = exe.eq_ignore_ascii_case(&self.set.game_exe);
                c.rect(a.x, a.y, a.w, a.h, if a.has(mx, my) { PANEL_HI } else { PANEL });
                if current { c.rect(a.x, a.y, 3, a.h, ORANGE); }
                c.line(exe, a.x + 9, a.y, 158, a.h, if current { ORANGE } else { CREAM }, false, DT_LEFT);
                c.line(title, a.x + 173, a.y, a.w - 178, a.h, DIM, false, DT_LEFT);
                self.hits.push((a, Action::App(n)));
            }
            if list.len() > ROWS {
                let (track, n) = (214, list.len() as i32);
                c.rect(x + w - 5, 43, 4, track, PANEL);
                c.rect(x + w - 5, 43 + self.scroll as i32 * track / n, 4, ROWS as i32 * track / n, ORANGE);
            }
        }
        // A map of the game window. The box in it can be drawn, moved and resized.
        if area_page {
            let m = Area { x: LEFT + 2, y: y + 8, w: 160, h: 90 };
            c.block(m.x - 3, m.y - 3, m.w + 6, m.h + 6, MAT);
            let (l, t, r, b) = (m.x + al * m.w / 100, m.y + at * m.h / 100, m.x + ar * m.w / 100, m.y + ab * m.h / 100);
            c.rect(l, t, r - l, b - t, ORANGE);
            c.rect(l + 2, t + 2, r - l - 4, b - t - 4, ORANGE_LO);
            for (x, y) in [(l, t), (r - 5, t), (l, b - 5), (r - 5, b - 5)] { c.rect(x, y, 5, 5, CREAM); }
            self.hits.push((Area { x: m.x - 3, y: m.y - 3, w: m.w + 6, h: m.h + 6 }, Action::Map));
            for (i, (text, action)) in [("Pick on screen", Action::Pick), ("Whole window", Action::WholeArea)].into_iter().enumerate() {
                let a = Area { x: LEFT + 184, y: m.y + 8 + i as i32 * 38, w: RIGHT - LEFT - 184, h: 30 };
                let hot = a.has(mx, my);
                c.block(a.x, a.y, a.w, a.h, if i == 0 { if hot { CREAM } else { ORANGE } } else if hot { PANEL_HI } else { MAT });
                c.line(text, a.x, a.y, a.w, a.h, if i == 0 { INK } else { CREAM }, true, DT_CENTER);
                self.hits.push((a, action));
            }
        }

        c.block(10, 270, W - 158, 44, INK);
        let hovered = if self.apps.is_some() { None } else {
            self.rows.iter().find(|(a, _)| a.has(mx, my)).map(|&(_, i)| {
                let f = field(i);
                let (kind, value) = (if presets::recommended(f.name).is_some() { "Recommended" } else { "Default" }, presets::restore_value(f.name));
                format!("{}. {kind}: {value} (double-click).", f.help)
            }).or(preset_help)
        };
        let hovered = hovered.as_deref();
        if self.note != self.shown_note { (self.shown_note, self.note_time) = (self.note.clone(), std::time::Instant::now()); }
        let fresh = !self.note.is_empty() && (hovered.is_none() || self.delete_asked.is_some() || self.note_time.elapsed().as_secs() < 4);
        let help = if self.catching.is_some_and(|i| field(i).kind == Kind::Press) { "Press one key to send on a match. Escape cancels." }
            else if self.catching.is_some() { "Press the new shortcut, for example Ctrl+B. Escape cancels." }
            else if self.apps.is_some() { "Choose the game. Scroll for more, or click outside the list to close it." }
            else if fresh { &self.note }
            else if self.pages[self.page] == PRESETS && hovered.is_none() { "Click a preset to use it. Your own presets keep everything except the shortcuts, also your picture." }
            else if self.pages[self.page].starts_with("Shortcuts") && hovered.is_none() { "Click a shortcut, then press the new one. Red means two of them use the same keys." }
            else if page_name(self.pages[self.page]) == "Image" && hovered.is_none() { "Use a tight cut-out of the button. You can also drop a picture file on this window." }
            else if monitor_page && hovered.is_none() { "A live picture of the fake monitor. A green frame means the game is on it." }
            else if area_page && hovered.is_none() { "Drag in the map to draw a box, move it, or pull its edges. Pick on screen lets you draw it on the game itself." }
            else { hovered.unwrap_or("Point at a setting to see what it does. Click a number to type it.") };
        c.text(help, Area { x: 18, y: 272, w: W - 174, h: 40 }, CREAM, false, DT_WORDBREAK);
        // After a reset or a preset, the lower button takes it back.
        let page_reset = self.pages[self.page] != PRESETS;
        let last = if self.before.is_some() { ("Undo", Action::Undo) } else { ("Restore defaults", Action::RestoreAll) };
        for (y, text, action, useful) in [(270, "Reset page", Action::Reset, page_reset), (293, last.0, last.1, true)] {
            let a = Area { x: W - 142, y, w: 132, h: 21 };
            let undo = action == Action::Undo;
            c.block(a.x, a.y, a.w, a.h, if undo { ORANGE } else if useful && a.has(mx, my) { PANEL_HI } else { PANEL });
            c.line(text, a.x, a.y, a.w, a.h, if undo { INK } else if useful { CREAM } else { DIM }, true, DT_CENTER);
            if useful { self.hits.push((a, action)); }
        }
        unsafe { GdiFlush(); }
    }
}

// While waiting for a shortcut, keys are read before Windows turns them into shortcuts.
// Otherwise the running clicker would react to them and this window would never see them.
static CATCHING: AtomicBool = AtomicBool::new(false);
static HOOK: AtomicIsize = AtomicIsize::new(0);
static WINDOW: AtomicIsize = AtomicIsize::new(0);

unsafe extern "system" fn key_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && CATCHING.load(Relaxed) && matches!(w as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
        let vk = (*(l as *const KBDLLHOOKSTRUCT)).vkCode;
        let modifier = matches!(vk as u16, VK_SHIFT | VK_CONTROL | VK_MENU | VK_LWIN | VK_RWIN | VK_LSHIFT..=VK_RMENU);
        if !modifier {
            let held = |k: u16, m: u32| if GetAsyncKeyState(k as i32) < 0 { m } else { 0 };
            let mods = held(VK_CONTROL, MOD_CONTROL) | held(VK_MENU, MOD_ALT) | held(VK_SHIFT, MOD_SHIFT) | held(VK_LWIN, MOD_WIN) | held(VK_RWIN, MOD_WIN);
            CATCHING.store(false, Relaxed);
            PostMessageW(WINDOW.load(Relaxed) as HWND, WM_KEY_CAUGHT, mods as usize, vk as isize);
            return 1;
        }
    }
    CallNextHookEx(null_mut(), code, w, l)
}

fn start_catching() {
    unsafe {
        CATCHING.store(true, Relaxed);
        HOOK.store(SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_hook), null_mut(), 0) as isize, Relaxed);
    }
}

fn stop_catching(app: &mut App) {
    app.catching = None;
    CATCHING.store(false, Relaxed);
    let hook = HOOK.swap(0, Relaxed);
    if hook != 0 { unsafe { UnhookWindowsHookEx(hook as HHOOK); } }
}

unsafe fn dropped_file(h: HDROP) -> Option<String> {
    let mut buf = [0u16; 1024];
    let n = DragQueryFileW(h, 0, buf.as_mut_ptr(), 1024);
    (n > 0).then(|| String::from_utf16_lossy(&buf[..n as usize]))
}

/// Windows' own window for choosing a picture.
unsafe fn ask_for_file(owner: HWND, title: &str) -> Option<String> {
    let filter = control::wide("Pictures\0*.png;*.jpg;*.jpeg;*.bmp;*.gif;*.tif;*.tiff\0");
    let (title, mut buf) = (control::wide(title), [0u16; 1024]);
    let mut o: OPENFILENAMEW = zeroed();
    o.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    (o.hwndOwner, o.lpstrFilter, o.lpstrTitle) = (owner, filter.as_ptr(), title.as_ptr());
    (o.lpstrFile, o.nMaxFile) = (buf.as_mut_ptr(), 1024);
    o.Flags = OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER;
    if GetOpenFileNameW(&mut o) == 0 { return None; }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(1024);
    Some(String::from_utf16_lossy(&buf[..n]))
}

thread_local!(static APP: RefCell<Option<App>> = const { RefCell::new(None) });

/// Where the enlarged picture sits in the window: x, y, scale.
unsafe fn placement(hwnd: HWND) -> (i32, i32, i32) {
    let mut r: RECT = zeroed();
    GetClientRect(hwnd, &mut r);
    let s = (r.right / W).min(r.bottom / H).max(1);
    ((r.right - W * s) / 2, (r.bottom - H * s) / 2, s)
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // There is no title bar; the empty part of the header moves the window instead.
    if msg == WM_NCHITTEST {
        let mut p = POINT { x: (l & 0xFFFF) as i16 as i32, y: (l >> 16 & 0xFFFF) as i16 as i32 };
        ScreenToClient(hwnd, &mut p);
        let (ox, oy, s) = placement(hwnd);
        let (x, y) = ((p.x - ox).div_euclid(s), (p.y - oy).div_euclid(s));
        let button = APP.with(|a| a.try_borrow().is_ok_and(|a| a.as_ref().is_some_and(|a| a.hits.iter().any(|(r, _)| r.has(x, y)))));
        return if y < 36 && !button { HTCAPTION as LRESULT } else { HTCLIENT as LRESULT };
    }
    let handled = APP.with(|cell| {
        // Windows can call back while a message is being handled; those take the default path.
        let Ok(mut guard) = cell.try_borrow_mut() else { return false };
        let Some(app) = guard.as_mut() else { return false };
        let point = || {
            let (ox, oy, s) = placement(hwnd);
            (((l & 0xFFFF) as i16 as i32 - ox).div_euclid(s), ((l >> 16 & 0xFFFF) as i16 as i32 - oy).div_euclid(s))
        };
        match msg {
            WM_PAINT => {
                app.draw();
                let mut ps: PAINTSTRUCT = zeroed();
                let dc = BeginPaint(hwnd, &mut ps);
                let (x, y, s) = placement(hwnd);
                if let Some(p) = &app.preview {
                    // Left out of the enlarged picture below, so it does not flicker.
                    let (px, py, pw, ph) = (x + p.at.x * s, y + p.at.y * s, p.at.w * s, p.at.h * s);
                    StretchBlt(dc, px, py, pw, ph, p.dc, 0, 0, p.size.0, p.size.1, SRCCOPY);
                    ExcludeClipRect(dc, px, py, px + pw, py + ph);
                }
                SetStretchBltMode(dc, COLORONCOLOR);
                StretchBlt(dc, x, y, W * s, H * s, app.canvas.dc, 0, 0, W, H, SRCCOPY);
                EndPaint(hwnd, &ps);
                return true;
            }
            WM_MOUSEMOVE => {
                app.mouse = point();
                app.slide(app.mouse.0);
                app.map_move(app.mouse.0, app.mouse.1);
                if app.map_drag.is_none() && !matches!(app.drag, Some((Action::Slide(..), _))) {
                    InvalidateRect(hwnd, null(), 0);
                    return true;
                }
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let twice = msg == WM_LBUTTONDBLCLK;
                let (x, y) = point();
                app.mouse = (x, y);
                if twice { app.double(x, y); } else { app.down(x, y); }
                if app.drag.is_some() { SetCapture(hwnd); }
            }
            WM_LBUTTONUP => {
                app.mouse = point();
                app.slide(app.mouse.0);
                app.map_move(app.mouse.0, app.mouse.1);
                app.up();
                ReleaseCapture();
            }
            WM_CAPTURECHANGED => app.up(),
            WM_KEYDOWN if app.typing.is_none() && page_name(app.pages[app.page]) == "Image" => app.move_pixel(w as u16),
            WM_CHAR => {
                if app.typing.is_none() && app.naming.is_none() && w == 22 { app.paste(); } // Ctrl+V
                if app.naming.is_some() && w == 13 { app.save_preset(); }
                if w == 27 { app.naming = None; }
                let name = app.naming.as_mut().filter(|n| n.chars().count() < 24 || w == 8);
                let Some(text) = name.or(app.typing.as_mut().map(|t| &mut t.1)) else { InvalidateRect(hwnd, null(), 0); return true };
                match w as u32 {
                    8 => { text.pop(); }
                    13 => app.finish_typing(),
                    27 => app.typing = None,
                    c if c >= 32 && text.len() < 60 => text.extend(char::from_u32(c)),
                    _ => {}
                }
            }
            WM_KEY_CAUGHT => {
                app.caught(w as u32, l as u32);
                stop_catching(app);
            }
            WM_KILLFOCUS => {
                app.finish_typing();
                stop_catching(app);
            }
            WM_MOUSEWHEEL => {
                let up = (w >> 16) as i16 > 0;
                app.scroll = if up { app.scroll.saturating_sub(2) } else { app.scroll + 2 };
            }
            WM_DROPFILES => {
                let path = dropped_file(w as HDROP);
                DragFinish(w as HDROP);
                if let Some(p) = path { app.use_image(Image::load(p.as_ref())); }
            }
            WM_TIMER if w == PREVIEW_TIMER => {
                if app.refresh_preview() { InvalidateRect(hwnd, null(), 0); }
                return true;
            }
            WM_TIMER => if !app.sync() & !app.refresh_image() && std::mem::replace(&mut app.status, control::status()) == app.status {
                app.update_shade(hwnd);
                return true;
            },
            // Only repositions the overlay; Windows still handles the message itself.
            WM_MOVE | WM_SIZE | WM_ACTIVATE => {
                app.update_shade(hwnd);
                return false;
            }
            WM_PICKED => {
                if w != usize::MAX {
                    app.save_area([0, 8, 16, 24].map(|s| (w >> s & 255) as i32));
                    if l == 1 { app.note += " The game was not found, so the whole screen was used."; }
                }
            }
            WM_DESTROY => {
                app.finish_typing();
                stop_catching(app);
                PostQuitMessage(0);
                return true;
            }
            _ => return false,
        }
        app.update_shade(hwnd);
        InvalidateRect(hwnd, null(), 0);
        true
    });
    // Outside the closure, because these cause more messages for this window.
    if msg == WM_FILE_DIALOG {
        let test = w == 1;
        if let Some(path) = ask_for_file(hwnd, if test { "Choose a screenshot of the game" } else { "Choose a picture of the button" }) {
            APP.with(|a| if let Some(app) = a.borrow_mut().as_mut() {
                if test { app.note = explain::explain(&app.set, app.file.folder(), path.as_ref()).0; } else { app.use_image(Image::load(path.as_ref())); }
            });
            InvalidateRect(hwnd, null(), 0);
        }
        return 0;
    }
    if msg == WM_START_PICK {
        ShowWindow(hwnd, SW_MINIMIZE);
        let exe = APP.with(|a| a.borrow().as_ref().map(|a| a.set.game_exe.clone())).unwrap_or_default();
        picker::start(hwnd, exe);
        return 0;
    }
    if msg == WM_PICKED {
        ShowWindow(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd);
    }
    if handled { 0 } else { DefWindowProcW(hwnd, msg, w, l) }
}

#[test]
fn pick_and_reload_target() {
    use std::fs;
    let dir = std::env::temp_dir().join(format!("orangeduck-point-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let mut app = App::new();
    app.file.path = dir.join("settings.txt");
    app.set = Settings::default();
    app.page = app.pages.iter().position(|p| *p == "Pressing").unwrap();
    app.draw();
    app.down(355,88);
    assert_eq!(app.set.get("on_find"), "Right");
    let frame: Vec<u32> = include_bytes!("../../tests/pump.bgra").chunks_exact(4)
        .map(|p| u32::from_le_bytes(p.try_into().unwrap()) | 0xff000000).collect();
    let px = (79..219).flat_map(|y| frame[y*413+124..y*413+270].iter().copied()).collect();
    app.use_image(Some(Image { w:146,h:140,px }));
    app.draw();
    let a = app.hits.iter().find(|(_,action)| *action == Action::Pixel).unwrap().0;
    app.down(a.x, a.y+a.h-1);
    app.move_pixel(VK_RIGHT);
    app.move_pixel(VK_UP);
    assert_eq!(app.set.get("click_pixel"), "1,138");
    app.presets().save("target",&app.set).unwrap();
    app.down(480,164);
    assert_eq!(app.set.get("click_pixel"), "center");
    let mut loaded = Settings::default();
    app.presets().load("target", &mut loaded).unwrap();
    assert_eq!(loaded.get("on_find"), "Right");
    let (mut detector, err) = detect::Detector::load(&loaded,&dir);
    assert!(err.is_none());
    let b = detector.find(&frame,413,frame.len()/413).unwrap();
    let point = detector.target(b);
    assert_eq!((point.x,point.y), (125,217));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn preview_includes_both_edges() {
    for size in [8, 150, 301] {
        assert_eq!(preview_pixel(0,150,size), 0);
        assert_eq!(preview_pixel(149,150,size), size-1);
    }
}

/// Saves every page as a picture, to check the look without opening a window.
fn save_pictures(folder: &str) {
    let mut app = App::new();
    for p in 0..app.pages.len() + 3 {
        app.page = p.min(app.pages.len() - 1);
        if p == app.pages.len() { app.apps = Some(game::running_apps()); }
        app.mouse = (200, 60);
        app.draw();
        if p > app.pages.len() { picker::draw_bar(&mut app.canvas, p > app.pages.len() + 1, true); }
        unsafe { GdiFlush(); }
        let px = unsafe { std::slice::from_raw_parts(app.canvas.bits.cast::<u8>(), (W * H * 4) as usize) };
        let _ = std::fs::write(format!("{folder}/page{p}.bgra"), px);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let [_, flag, folder] = &args[..] {
        if flag == "--pictures" { return save_pictures(folder); }
    }
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let class: Vec<u16> = "OrangeDuckUI\0".encode_utf16().collect();
        let title: Vec<u16> = "OrangeDuck Image Clicker UI\0".encode_utf16().collect();
        let open = FindWindowW(class.as_ptr(), null());
        if !open.is_null() {
            ShowWindow(open, SW_RESTORE);
            SetForegroundWindow(open);
            return;
        }
        let mut wc: WNDCLASSW = zeroed();
        wc.style = CS_DBLCLKS;
        wc.lpfnWndProc = Some(wndproc);
        wc.lpszClassName = class.as_ptr();
        wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        wc.hbrBackground = CreateSolidBrush(0x30201B); // MAT, as BGR
        RegisterClassW(&wc);
        let scale = ((GetSystemMetrics(SM_CXSCREEN) * 3 / 5) / W).max(1);
        let (w, h) = (W * scale, H * scale);
        let (x, y) = ((GetSystemMetrics(SM_CXSCREEN) - w) / 2, (GetSystemMetrics(SM_CYSCREEN) - h) / 2);
        APP.with(|a| *a.borrow_mut() = Some(App::new()));
        let hwnd = CreateWindowExW(0, class.as_ptr(), title.as_ptr(), WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX, x, y, w, h, null_mut(), null_mut(), null_mut(), null());
        WINDOW.store(hwnd as isize, Relaxed);
        ShowWindow(hwnd, SW_SHOWDEFAULT);
        DragAcceptFiles(hwnd, 1);
        SetTimer(hwnd, 1, 400, None);
        SetTimer(hwnd, PREVIEW_TIMER, 200, None);
        let mut m: MSG = zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}
