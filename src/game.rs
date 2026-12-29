//! Finding the game window and the part of it to search. Used by both programs.
use crate::settings::Settings;
use std::{mem::zeroed, ptr::null_mut};
use windows_sys::Win32::{Foundation::*, Graphics::{Dwm::*, Gdi::ClientToScreen}, System::Threading::*, UI::WindowsAndMessaging::*};

/// Program file name of the process a window belongs to.
unsafe fn exe_name(hwnd: HWND) -> Option<String> {
    let mut pid = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
    if proc.is_null() { return None; }
    let (mut buf, mut len) = ([0u16; 512], 512u32);
    let ok = QueryFullProcessImageNameW(proc, 0, buf.as_mut_ptr(), &mut len) != 0;
    CloseHandle(proc);
    ok.then(|| String::from_utf16_lossy(&buf[..len as usize]).rsplit('\\').next().unwrap_or("").to_string())
}

unsafe fn is_game(hwnd: HWND, exe: &str) -> bool { exe_name(hwnd).is_some_and(|n| n.eq_ignore_ascii_case(exe)) }

unsafe extern "system" fn list_window(hwnd: HWND, out: LPARAM) -> i32 {
    let list = &mut *(out as *mut Vec<(String, String)>);
    let mut cloaked = 0u32; // set for hidden Store apps and other virtual desktops
    DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED as u32, &mut cloaked as *mut u32 as *mut _, 4);
    if IsWindowVisible(hwnd) == 0 || cloaked != 0 || GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0 { return 1; }
    let mut title = [0u16; 128];
    let n = GetWindowTextW(hwnd, title.as_mut_ptr(), 128);
    if n == 0 { return 1; }
    if let Some(exe) = exe_name(hwnd) {
        if !list.iter().any(|(e, _)| e.eq_ignore_ascii_case(&exe)) { list.push((exe, String::from_utf16_lossy(&title[..n as usize]))); }
    }
    1
}

/// Program names and window titles of all apps with a window, sorted by name.
#[allow(dead_code)]
pub fn running_apps() -> Vec<(String, String)> {
    let mut list: Vec<(String, String)> = Vec::new();
    unsafe { EnumWindows(Some(list_window), &mut list as *mut _ as LPARAM); }
    list.sort_by_key(|(e, _)| e.to_lowercase());
    list
}

unsafe extern "system" fn on_window(hwnd: HWND, out: LPARAM) -> i32 {
    let search = &mut *(out as *mut (&str, HWND));
    if IsWindowVisible(hwnd) != 0 && GetWindowTextLengthW(hwnd) > 0 && is_game(hwnd, search.0) {
        search.1 = hwnd;
        return 0;
    }
    1
}

pub fn find_game(exe: &str) -> HWND {
    let mut search: (&str, HWND) = (exe, null_mut());
    unsafe { EnumWindows(Some(on_window), &mut search as *mut _ as LPARAM); }
    search.1
}

/// The game picture's area on screen, without title bar.
pub unsafe fn game_area(hwnd: HWND) -> Option<RECT> {
    let (mut r, mut p): (RECT, POINT) = (zeroed(), zeroed());
    if GetClientRect(hwnd, &mut r) == 0 || ClientToScreen(hwnd, &mut p) == 0 || r.right < 100 || r.bottom < 100 { return None; }
    Some(RECT { left: p.x, top: p.y, right: p.x + r.right, bottom: p.y + r.bottom })
}

/// The part of the game window to search.
pub fn search_area(r: RECT, s: &Settings) -> Option<RECT> {
    let at = |from: i32, to: i32, percent: u32| from + ((to - from) as i64 * percent.min(100) as i64 / 100) as i32;
    let a = RECT {
        left: at(r.left, r.right, s.search_left), top: at(r.top, r.bottom, s.search_top),
        right: at(r.left, r.right, s.search_right), bottom: at(r.top, r.bottom, s.search_bottom),
    };
    (a.right - a.left >= 20 && a.bottom - a.top >= 20).then_some(a)
}

/// A box on screen as left, top, right, bottom percent of the game window, rounded outwards.
#[allow(dead_code)]
pub fn to_percent(area: RECT, b: RECT) -> [u32; 4] {
    let p = |v: i32, from: i32, to: i32, up: i32| {
        let size = (to - from).max(1);
        (((v - from).clamp(0, size) * 100 + up * (size - 1)) / size) as u32
    };
    [p(b.left, area.left, area.right, 0), p(b.top, area.top, area.bottom, 0), p(b.right, area.left, area.right, 1), p(b.bottom, area.top, area.bottom, 1)]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn picked_box_is_always_inside_the_searched_part() {
        let area = RECT { left: -300, top: 40, right: 1620, bottom: 1120 };
        for (l, t, r, b) in [(-300, 40, 1620, 1120), (278, 505, 431, 660), (0, 41, 33, 99), (1500, 1000, 1619, 1119)] {
            let [sl, st, sr, sb] = to_percent(area, RECT { left: l, top: t, right: r, bottom: b });
            let s = Settings { search_left: sl, search_top: st, search_right: sr, search_bottom: sb, ..Default::default() };
            let got = search_area(area, &s).unwrap();
            assert!(got.left <= l && got.top <= t && got.right >= r - 1 && got.bottom >= b - 1);
            assert!(l - got.left <= 20 && got.right - r <= 20 && t - got.top <= 11 && got.bottom - b <= 11);
        }
    }
}
