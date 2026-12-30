//! OrangeDuck Image Clicker: watches a game and presses a button when it appears.
#![windows_subsystem = "windows"]

mod control;
mod detect;
mod display;
mod explain;
mod game;
mod guard;
mod image;
mod log;
mod overlay;
mod settings;
mod sound;
mod template;

use control::{wide, Control};
use detect::{Button, Detector};
use display::{Moved, VirtualScreen};
use game::{find_game, game_area, search_area};
use overlay::Overlay;
use settings::{Press, Key, Settings, SettingsFile};
use sound::{Player, Sound};
use std::{mem::{size_of, zeroed}, ptr::{null, null_mut}, thread::sleep, time::{Duration, Instant}};
use windows_sys::Win32::{
    Foundation::*, Graphics::Gdi::*,
    System::{Console::*, Power::*, SystemInformation::GetTickCount, Threading::*},
    Storage::Xps::PrintWindow,
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

/// Check rate while the game is not in front.
const NOT_IN_FRONT_MS: u32 = 500;

/// Reused screen capture buffer, so nothing is allocated per frame.
struct Capture { screen: HDC, mem: HDC, bmp: HBITMAP, old: HGDIOBJ, bits: *mut u32, w: i32, h: i32, part: Vec<u32> }

impl Capture {
    fn new() -> Self {
        unsafe {
            let screen = GetDC(null_mut());
            Capture { screen, mem: CreateCompatibleDC(screen), bmp: null_mut(), old: null_mut(), bits: null_mut(), w: 0, h: 0, part: Vec::new() }
        }
    }

    fn free_bitmap(&mut self) {
        if !self.bmp.is_null() {
            unsafe { SelectObject(self.mem, self.old); DeleteObject(self.bmp); }
            self.bmp = null_mut();
        }
        (self.w, self.h) = (0, 0);
    }

    /// Makes the bitmap fit the wanted size.
    fn resize(&mut self, w: i32, h: i32) -> bool {
        unsafe {
            if (w, h) != (self.w, self.h) {
                self.free_bitmap();
                let mut bi: BITMAPINFO = zeroed();
                bi.bmiHeader = BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h,
                    biPlanes: 1, biBitCount: 32, ..zeroed()
                };
                let mut bits = null_mut();
                self.bmp = CreateDIBSection(self.screen, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
                if self.bmp.is_null() { return false; }
                self.old = SelectObject(self.mem, self.bmp);
                self.bits = bits.cast();
                (self.w, self.h) = (w, h);
            }
        }
        true
    }

    /// Copies the window's own picture, even while other windows cover it, and cuts out
    /// the part to search. Both areas are in screen pixels.
    fn grab_covered(&mut self, hwnd: HWND, whole: &RECT, part: &RECT) -> Option<&[u32]> {
        const CLIENT_AREA_WITH_GPU_CONTENT: u32 = 3;
        let (w, h) = (whole.right - whole.left, whole.bottom - whole.top);
        if !self.resize(w, h) { return None; }
        unsafe {
            if PrintWindow(hwnd, self.mem, CLIENT_AREA_WITH_GPU_CONTENT) == 0 { return None; }
            GdiFlush();
            let all = std::slice::from_raw_parts(self.bits, (w * h) as usize);
            self.part.clear();
            for y in part.top - whole.top..part.bottom - whole.top {
                let row = (y * w) as usize;
                self.part.extend_from_slice(&all[row + (part.left - whole.left) as usize..row + (part.right - whole.left) as usize]);
            }
        }
        Some(&self.part)
    }

    fn grab(&mut self, r: &RECT) -> Option<&[u32]> {
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        if !self.resize(w, h) { return None; }
        unsafe {
            // Fails while the PC is locked; the caller just tries again later.
            if BitBlt(self.mem, 0, 0, w, h, self.screen, r.left, r.top, SRCCOPY) == 0 { return None; }
            GdiFlush();
            Some(std::slice::from_raw_parts(self.bits, (w * h) as usize))
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.free_bitmap();
        unsafe { DeleteDC(self.mem); ReleaseDC(null_mut(), self.screen); }
    }
}

unsafe fn idle_ms() -> u32 {
    let mut i = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    GetLastInputInfo(&mut i);
    GetTickCount().wrapping_sub(i.dwTime)
}

unsafe fn mouse(flags: MOUSE_EVENT_FLAGS, x: i32, y: i32) {
    let (vx, vy) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
    let (vw, vh) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
    let norm = |v: i32, size: i32| ((v as i64 * 65536 + 32768) / size.max(1) as i64) as i32;
    let mut i: INPUT = zeroed();
    i.r#type = INPUT_MOUSE;
    i.Anonymous.mi = MOUSEINPUT {
        dx: norm(x - vx, vw), dy: norm(y - vy, vh), mouseData: 0,
        dwFlags: flags | MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, time: 0, dwExtraInfo: 0,
    };
    SendInput(1, &i, size_of::<INPUT>() as i32);
}

fn mouse_pair(action: Press) -> Option<(MOUSE_EVENT_FLAGS, MOUSE_EVENT_FLAGS)> {
    match action {
        Press::Left => Some((MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP)),
        Press::Right => Some((MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP)),
        Press::Middle => Some((MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP)),
        Press::Keyboard(_) => None,
    }
}

unsafe fn send_press(game: HWND, b: Button, action: Press, hold: u32, wait: u32) -> bool {
    let pause = |ms: u32| sleep(Duration::from_millis(ms as u64));
    if GetForegroundWindow() != game { return false; }
    if let Some((down, up)) = mouse_pair(action) {
        // Roblox needs real movement over the button before it accepts a click.
        mouse(0, b.x + 3, b.y);
        pause(wait);
        mouse(0, b.x, b.y);
        pause(wait);
        if GetForegroundWindow() != game { return false; }
        mouse(down, b.x, b.y);
        pause(hold);
        mouse(up, b.x, b.y);
    } else if let Press::Keyboard(k) = action {
        if [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN, k.vk as u16]
            .iter().any(|&vk| GetAsyncKeyState(vk as i32) < 0) { return false; }
        let mut input: INPUT = zeroed();
        input.r#type = INPUT_KEYBOARD;
        input.Anonymous.ki.wVk = k.vk as u16;
        input.Anonymous.ki.wScan = MapVirtualKeyW(k.vk, MAPVK_VK_TO_VSC) as u16;
        if matches!(k.vk as u16, VK_INSERT | VK_DELETE | VK_HOME | VK_END | VK_PRIOR | VK_NEXT) {
            input.Anonymous.ki.dwFlags = KEYEVENTF_EXTENDEDKEY;
        }
        if SendInput(1, &input, size_of::<INPUT>() as i32) == 0 { return false; }
        pause(hold);
        input.Anonymous.ki.dwFlags |= KEYEVENTF_KEYUP;
        SendInput(1, &input, size_of::<INPUT>() as i32);
    }
    pause(wait);
    true
}

unsafe fn press(game: HWND, b: Button, set: &Settings) -> bool {
    let mut old: POINT = zeroed();
    let restore = set.move_mouse_back && mouse_pair(set.on_find).is_some() && GetCursorPos(&mut old) != 0;
    let sent = send_press(game, b, set.on_find, set.hold_ms, 16);
    if restore { mouse(0, old.x, old.y); }
    sent
}

/// Brings a window to the front and waits until it is there.
unsafe fn bring_to_front(hwnd: HWND) -> bool {
    if IsIconic(hwnd) != 0 { ShowWindow(hwnd, SW_RESTORE); }
    for attempt in 0..25 {
        let front = GetForegroundWindow();
        if front == hwnd { return true; }
        // Windows refuses focus changes from programs in the background, more so while the
        // user is typing. Sharing the front window's input state for a moment lifts that.
        let (me, other) = (GetCurrentThreadId(), GetWindowThreadProcessId(front, null_mut()));
        let shared = other != 0 && other != me && IsHungAppWindow(front) == 0 && AttachThreadInput(me, other, 1) != 0;
        SetForegroundWindow(hwnd);
        if shared { AttachThreadInput(me, other, 0); }
        if attempt >= 3 && GetForegroundWindow() != hwnd {
            // Holding Alt also lifts it. The unused key stops a menu from opening.
            const UNUSED: u8 = 0xE8;
            keybd_event(VK_MENU as u8, 0, 0, 0);
            keybd_event(UNUSED, 0, 0, 0);
            keybd_event(UNUSED, 0, KEYEVENTF_KEYUP, 0);
            SetForegroundWindow(hwnd);
            keybd_event(VK_MENU as u8, 0, KEYEVENTF_KEYUP, 0);
        }
        for _ in 0..12 {
            if GetForegroundWindow() == hwnd { return true; }
            sleep(Duration::from_millis(1));
        }
    }
    false
}

/// Presses while another program is in use: switch to the game, press, and switch back.
/// What the user types or does with the mouse meanwhile is handed over afterwards.
unsafe fn press_covered(game: HWND, b: Button, set: &Settings, wait_ms: u32) -> bool {
    let guard = guard::Guard::start();
    let before = GetForegroundWindow();
    let mut old: POINT = zeroed();
    GetCursorPos(&mut old);
    let ready = bring_to_front(game) && {
        sleep(Duration::from_millis(wait_ms as u64));
        send_press(game, b, set.on_find, set.hold_ms.max(wait_ms), wait_ms)
    };
    if !before.is_null() && IsWindow(before) != 0 { bring_to_front(before); }
    let (dx, dy) = guard.moved();
    mouse(0, old.x + dx, old.y + dy);
    drop(guard);
    ready
}

fn keep_awake(on: bool) {
    let f = if on { ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED } else { ES_CONTINUOUS };
    unsafe { SetThreadExecutionState(f); }
}

fn load_detector(set: &Settings, file: &SettingsFile) -> Detector {
    let (det, problem) = Detector::load(set, file.folder());
    if let Some(p) = problem { say!("{p}"); }
    det
}

/// Plays a sound if sounds, and this kind of sound, are switched on.
fn play(player: &Player, s: &Settings, sound: Sound) {
    let on = match sound {
        Sound::On | Sound::Off => s.sound_toggle,
        Sound::Found => s.sound_found,
        Sound::Click => s.sound_click,
        Sound::GameFound | Sound::GameLost => s.sound_game,
    };
    if s.sounds && on { player.play(sound); }
}

fn on_off(on: bool) -> (&'static str, Sound) { if on { ("ON", Sound::On) } else { ("OFF", Sound::Off) } }

fn shortcuts(s: &Settings) -> [(Key, &'static str); 4] {
    [(s.key_pause, "pause / resume"), (s.key_quit, "quit"), (s.key_sounds, "sounds"), (s.key_box, "box")]
}

/// Registers all shortcuts, replacing earlier ones. Their IDs are 1 to 4 in this order.
unsafe fn register_keys(s: &Settings) {
    for id in 1..=4 { UnregisterHotKey(null_mut(), id); }
    for (id, (k, what)) in (1..).zip(shortcuts(s)) {
        if RegisterHotKey(null_mut(), id, MOD_NOREPEAT | k.mods, k.vk) == 0 {
            say!("{k} ({what}) is already used by something else. Choose another key in settings.txt.");
        } else {
            say!("  {k} = {what}");
        }
    }
}

fn main() {
    // --watch: shows the box and plays sounds, but never touches the mouse or window focus.
    let watch = std::env::args().any(|a| a == "--watch");
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS); } // shows messages when started from a terminal
    let message = |text: &str| unsafe { MessageBoxW(null_mut(), wide(text).as_ptr(), wide("OrangeDuck Image Clicker").as_ptr(), MB_OK | MB_SETFOREGROUND); };
    // An image dropped on the program: explain what the detector sees in it.
    if let Some(path) = std::env::args().skip(1).find(|a| !a.starts_with("--")) {
        let (file, set) = SettingsFile::open();
        let (short, details) = explain::explain(&set, file.folder(), path.as_ref());
        message(&format!("{short}\n\n{details}"));
        return;
    }
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _mutex = CreateMutexW(null(), 0, control::shared(control::INSTANCE).as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            message("It is already running. Use the UI version or its quit shortcut to stop it.");
            return;
        }
        let control = Control::new();
        control.show_running(true);
        let (mut file, mut set) = SettingsFile::open();
        log::open(&file.path.with_file_name("log.txt"));
        say!("OrangeDuck Image Clicker is ON{}", if watch || !set.click { " (watching only, no clicks)" } else { "" });
        register_keys(&set);
        say!("Settings: {}", file.path.display());
        let mut player = Player::new(set.volume.min(100));
        let mut frame = Overlay::new();
        keep_awake(set.keep_awake);
        play(&player, &set, Sound::On);

        let (mut cap, mut det) = (Capture::new(), load_detector(&set, &file));
        let (mut screen, mut moved, mut screen_failed): (Option<VirtualScreen>, Option<Moved>, bool) = (None, None, false);
        let mut picture = file.picture_time(&set);
        let (mut on, mut presses, mut game, mut seen) = (true, 0u64, null_mut() as HWND, false);
        let (mut seen_since, mut screen_check) = (Instant::now(), Instant::now());
        let (mut next, mut settings_check, mut box_until) = (Instant::now(), Instant::now(), Instant::now());
        let (mut frames, mut spent, mut report) = (0u32, Duration::ZERO, Instant::now());
        loop {
            // Sleeps with no CPU use until the next check or a hotkey.
            let left = next.saturating_duration_since(Instant::now());
            // Wakes at least this often for settings changes and the fake monitor.
            let timeout = if on { left.as_micros().div_ceil(1000).min(500) as u32 } else { 1000 };
            let woke = MsgWaitForMultipleObjects(2, control.wake.as_ptr(), 0, timeout, QS_ALLINPUT);
            let mut quit = woke == WAIT_OBJECT_0;
            let mut toggle = woke == WAIT_OBJECT_0 + 1 && !on;
            let (mut flip_sounds, mut flip_box) = (false, false);
            let mut m: MSG = zeroed();
            while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
                if m.message != WM_HOTKEY {
                    DispatchMessageW(&m);
                    continue;
                }
                match m.wParam {
                    1 => toggle = !toggle,
                    2 => quit = true,
                    3 => flip_sounds = true,
                    4 => flip_box = true,
                    _ => {}
                }
            }
            if quit {
                frame.hide();
                if let Some(w) = moved.take() { w.put_back(); }
                drop(screen.take());
                keep_awake(false);
                say!("Stopped after {presses} presses.");
                if set.sounds && set.sound_toggle { player.play_fully(Sound::Off); }
                return;
            }
            if toggle {
                on = !on;
                control.show_running(on);
                keep_awake(on && set.keep_awake);
                if !on {
                    frame.hide();
                    seen = false;
                }
                next = Instant::now();
                say!("{}", if on { "ON" } else { "PAUSED" });
                play(&player, &set, on_off(on).1);
            }
            let after = |ms: u32| Instant::now() + Duration::from_millis(ms as u64);

            // Read edits before a shortcut saves the file, so they are not lost.
            if flip_sounds || flip_box || Instant::now() >= settings_check {
                settings_check = after(1000);
                let changed = file.changed();
                let now = file.picture_time(changed.as_ref().unwrap_or(&set));
                if now != picture && changed.as_ref().is_none_or(|new| new == &set) { det = load_detector(&set, &file); }
                picture = now;
                if let Some(new) = changed {
                    let old = std::mem::replace(&mut set, new);
                    if set != old {
                        say!("Settings reloaded.");
                        if shortcuts(&set) != shortcuts(&old) { register_keys(&set); }
                        if set.game_exe != old.game_exe { game = null_mut(); }
                        if !set.show_box { frame.hide(); }
                        keep_awake(on && set.keep_awake);
                        player.set_volume(set.volume.min(100));
                        det = load_detector(&set, &file);
                        next = Instant::now();
                    }
                }
            }
            if flip_sounds {
                // Heard both ways: the sound plays before sounds go off, or after they come on.
                if set.sounds { play(&player, &set, Sound::Off); }
                set.sounds = !set.sounds;
                if set.sounds { play(&player, &set, Sound::On); }
                file.save(&set);
                say!("Sounds {}", on_off(set.sounds).0);
            }
            if flip_box {
                set.show_box = !set.show_box;
                if !set.show_box { frame.hide(); }
                file.save(&set);
                say!("Box {}", on_off(set.show_box).0);
                play(&player, &set, on_off(set.show_box).1);
            }
            // Keep the game on the fake monitor while running. It comes back for picking a search area.
            if Instant::now() >= screen_check || toggle {
                screen_check = after(500);
                let picking = !FindWindowW(wide("PumpBar").as_ptr(), null()).is_null();
                if !set.fake_monitor { screen_failed = false; }
                if on && set.fake_monitor && !picking && !screen_failed && !game.is_null() && IsWindow(game) != 0 {
                    if screen.is_none() {
                        match VirtualScreen::new() {
                            Ok(s) => screen = Some(s),
                            Err(e) => {
                                screen_failed = true;
                                say!("{e}");
                            }
                        }
                    }
                    if moved.as_ref().is_some_and(|m| !m.is(game)) { moved = None; }
                    if let (None, Some(area)) = (&moved, screen.as_ref().and_then(|s| s.area())) {
                        moved = Moved::new(game, area);
                        if moved.is_some() { say!("The game is on the fake monitor."); }
                    }
                } else {
                    if let Some(w) = moved.take() {
                        w.put_back();
                        say!("The game is back on the normal screen.");
                    }
                    if !set.fake_monitor { screen = None; }
                }
            }
            // Other messages can wake the loop early, so only check when it is time.
            if !on || Instant::now() < next { continue; }
            next = after(set.check_every_ms);

            if game.is_null() || IsWindow(game) == 0 {
                if !game.is_null() {
                    say!("Game closed.");
                    play(&player, &set, Sound::GameLost);
                    frame.hide();
                    seen = false;
                }
                game = find_game(&set.game_exe);
                if game.is_null() { next = after(2000); continue; }
                say!("Game found.");
                play(&player, &set, Sound::GameFound);
            }
            let clicking = set.click && !watch;
            let covered = GetForegroundWindow() != game;
            if covered {
                frame.hide();
                let minimised = IsIconic(game) != 0;
                // Leave everything alone while a search area is being picked on screen.
                let picking = !FindWindowW(wide("PumpBar").as_ptr(), null()).is_null();
                let idle_long = set.refocus_after_idle_s > 0 && idle_ms() / 1000 >= set.refocus_after_idle_s;
                if clicking && !picking && idle_long && (minimised || !set.background_mode) { bring_to_front(game); }
                if picking || minimised || !set.background_mode {
                    seen = false;
                    next = after(NOT_IN_FRONT_MS);
                    continue;
                }
                next = after(set.check_every_ms.max(50));
            }
            let Some(whole) = game_area(game) else { continue };
            let Some(area) = search_area(whole, &set) else { continue };
            let t = Instant::now();
            let shot = if covered { cap.grab_covered(game, &whole, &area) } else { cap.grab(&area) };
            let Some(px) = shot else { next = after(1000); continue };
            let hit = det.find(px, (area.right - area.left) as usize, (area.bottom - area.top) as usize);
            spent += t.elapsed();
            frames += 1;
            if watch && report.elapsed() > Duration::from_secs(2) {
                println!("{frames} checks, {:?} each, button: {hit:?}", spent / frames);
                (frames, spent, report) = (0, Duration::ZERO, Instant::now());
            }
            let Some(b) = hit else {
                seen = false;
                if Instant::now() >= box_until { frame.hide(); }
                continue;
            };
            let b = Button { x: b.x + area.left, y: b.y + area.top, ..b };
            if !seen {
                play(&player, &set, Sound::Found);
                seen_since = Instant::now();
            }
            seen = true;
            let thick = set.box_thickness.clamp(1, 50) as i32;
            if set.show_box && !covered { frame.show(b.x, b.y, (b.w, b.h), set.box_found_color.bgr(), thick); }
            if clicking {
                let target = det.target(b);
                if let Press::Keyboard(k) = set.on_find {
                    if shortcuts(&set).iter().any(|&(shortcut, _)| shortcut == k) {
                        next = after(500);
                        continue;
                    }
                }
                if covered {
                    // Do not interrupt a mouse drag, and wait up to half a second for a pause in typing.
                    let held = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].iter().any(|&k| GetAsyncKeyState(k as i32) < 0);
                    let busy = idle_ms() < 300 && seen_since.elapsed() < Duration::from_millis(500);
                    if held || busy {
                        next = after(50);
                        continue;
                    }
                    if !press_covered(game, target, &set, set.switch_wait_ms.clamp(1, 200)) {
                        say!("Press skipped. Check game focus and held keys.");
                        next = after(500);
                        continue;
                    }
                    next = after(set.after_press_ms.max(300));
                } else {
                    if !press(game, target, &set) { next = after(50); continue; }
                    next = after(set.after_press_ms);
                }
                presses += 1;
                println!("Pressed ({presses})");
                play(&player, &set, Sound::Click);
                if set.show_box && !covered { frame.show(b.x, b.y, (b.w, b.h), set.box_pressed_color.bgr(), thick); }
            }
            box_until = after(set.box_stays_ms);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_pair_down_and_up() {
        assert_eq!(mouse_pair(Press::Left), Some((MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP)));
        assert_eq!(mouse_pair(Press::Middle), Some((MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP)));
        assert_eq!(mouse_pair(Press::Right), Some((MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP)));
        assert_eq!(mouse_pair(Press::Keyboard(Settings::default().key_pause)), None);
    }

    /// Captures and scans the real screen at the normal rate for 5 seconds. Never clicks.
    #[test]
    fn capture_cost() {
        unsafe {
            let set = Settings::default();
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let area = RECT { left: 0, top: 0, right: GetSystemMetrics(SM_CXSCREEN), bottom: GetSystemMetrics(SM_CYSCREEN) };
            let cpu = || {
                let mut t: [FILETIME; 4] = zeroed();
                let [a, b, c, d] = &mut t;
                GetProcessTimes(GetCurrentProcess(), a, b, c, d);
                let v = |f: &FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) / 10_000;
                v(c) + v(d)
            };
            let (mut cap, mut det) = (Capture::new(), Detector::new(&set));
            for wait in [set.check_every_ms, 100] {
                let (start, c0, mut spent, mut n) = (Instant::now(), cpu(), Duration::ZERO, 0);
                while start.elapsed() < Duration::from_secs(4) {
                    let t = Instant::now();
                    let px = cap.grab(&area).expect("capture failed");
                    std::hint::black_box(det.find(px, area.right as usize, area.bottom as usize));
                    spent += t.elapsed();
                    n += 1;
                    sleep(Duration::from_millis(wait as u64));
                }
                let used = (cpu() - c0) as f64 / start.elapsed().as_millis() as f64 * 100.0;
                println!("check_every_ms {wait}: {} checks/s, {:?} per check, {used:.1}% of one core", n / 4, spent / n);
            }
        }
    }

    /// Briefly shows a real box: it must be drawn, let clicks through and be hidden from capture.
    #[test]
    fn box_is_drawn_but_not_captured() {
        unsafe {
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let front = GetForegroundWindow();
            let (mut cap, mut o) = (Capture::new(), Overlay::new());
            let area = RECT { left: 100, top: 100, right: 400, bottom: 400 };
            let green = |cap: &mut Capture| cap.grab(&area).unwrap().iter().filter(|&&p| p & 0xFFFFFF == 0x40FF40).count();
            o.show(250, 250, (150, 150), 0x40FF40, 4);
            sleep(Duration::from_millis(100));
            let hidden = green(&mut cap);
            SetWindowDisplayAffinity(o.hwnd, WDA_NONE);
            sleep(Duration::from_millis(100));
            let drawn = green(&mut cap);
            let edge = POINT { x: 250 - 87, y: 250 };
            let under = WindowFromPoint(edge);
            let kept_focus = GetForegroundWindow() == front;
            o.hide();
            println!("box pixels: {drawn} drawn, {hidden} in capture");
            assert_eq!(drawn, 178 * 178 - 170 * 170);
            assert_eq!(hidden, 0);
            assert!(under != o.hwnd && kept_focus);
        }
    }
}
