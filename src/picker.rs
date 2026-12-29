//! Drawing over the real screen: the overlay for the searched part, and picking that
//! part by dragging a box, like a snipping tool. Everything here is hidden from screen
//! capture, so it never disturbs the clicker.
use crate::{game, Canvas, CREAM, INK, MAT, ORANGE, PANEL, PANEL_HI, WM_PICKED};
use std::{cell::{Cell, RefCell}, mem::zeroed, ptr::{null, null_mut}, sync::Once};
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*, UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*}};

const DARKNESS: u8 = 130; // 0 to 255
const FRAME: i32 = 4;
/// Size of the instruction bar before it is enlarged two times.
const BAR: (i32, i32) = (430, 34);
const CANCEL_X: i32 = 352;

pub fn whole_screen() -> RECT {
    unsafe { RECT { left: 0, top: 0, right: GetSystemMetrics(SM_CXSCREEN), bottom: GetSystemMetrics(SM_CYSCREEN) } }
}

unsafe fn window(class: &str, style: u32, alpha: u8) -> HWND {
    static CLASSES: Once = Once::new();
    CLASSES.call_once(|| {
        let bgr = |c: u32| (c & 0xFF) << 16 | (c & 0xFF00) | c >> 16;
        for (name, color, cursor) in [("PumpDark\0", 0, IDC_CROSS), ("PumpFrame\0", bgr(ORANGE), IDC_CROSS), ("PumpBar\0", bgr(INK), IDC_HAND)] {
            let name: Vec<u16> = name.encode_utf16().collect();
            let mut wc: WNDCLASSW = zeroed();
            wc.lpfnWndProc = Some(wndproc);
            wc.lpszClassName = name.as_ptr();
            wc.hbrBackground = CreateSolidBrush(color);
            wc.hCursor = LoadCursorW(null_mut(), cursor);
            RegisterClassW(&wc);
        }
    });
    let class: Vec<u16> = class.encode_utf16().chain([0]).collect();
    let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | style, class.as_ptr(), null(), WS_POPUP, 0, 0, 1, 1, null_mut(), null_mut(), null_mut(), null());
    SetLayeredWindowAttributes(hwnd, 0, alpha, LWA_ALPHA);
    // --capturable is for taking test pictures of the overlay.
    if !std::env::args().any(|a| a == "--capturable") { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE); }
    hwnd
}

/// Darkens an area except for a box, and draws a frame around that box.
#[derive(Clone, Copy)]
pub struct Shade { dark: HWND, frame: HWND, last: Option<[i32; 12]> }

impl Shade {
    pub fn new(click_through: bool) -> Self {
        let through = WS_EX_TRANSPARENT | WS_EX_NOACTIVATE;
        unsafe { Shade { dark: window("PumpDark", if click_through { through } else { 0 }, DARKNESS), frame: window("PumpFrame", through, 255), last: None } }
    }

    /// `cut` is left completely uncovered.
    pub fn show(&mut self, area: RECT, hole: RECT, cut: Option<RECT>) {
        let c = cut.unwrap_or(RECT { left: 0, top: 0, right: 0, bottom: 0 });
        let now = [area, hole, c].map(|r| [r.left, r.top, r.right, r.bottom]).concat().try_into().ok();
        if self.last == now { return; }
        self.last = now;
        unsafe {
            let place = |hwnd: HWND, r: RECT, holes: &[RECT]| {
                let region = CreateRectRgn(0, 0, r.right - r.left, r.bottom - r.top);
                for h in holes {
                    let h = CreateRectRgn(h.left - r.left, h.top - r.top, h.right - r.left, h.bottom - r.top);
                    CombineRgn(region, region, h, RGN_DIFF);
                    DeleteObject(h);
                }
                SetWindowRgn(hwnd, region, 1); // Windows owns the region now
                SetWindowPos(hwnd, HWND_TOPMOST, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            };
            place(self.dark, area, &[hole, c]);
            let inner = RECT { left: hole.left + FRAME, top: hole.top + FRAME, right: hole.right - FRAME, bottom: hole.bottom - FRAME };
            if hole.right - hole.left > 2 * FRAME && hole.bottom - hole.top > 2 * FRAME { place(self.frame, hole, &[inner, c]); } else { ShowWindow(self.frame, SW_HIDE); }
        }
    }

    pub fn hide(&mut self) {
        if self.last.take().is_some() { unsafe { ShowWindow(self.dark, SW_HIDE); ShowWindow(self.frame, SW_HIDE); } }
    }
}

/// Picking: first only the bar is shown, so the user can switch windows. Then the
/// game is darkened and a box can be dragged.
#[derive(Clone, Copy)]
struct Pick { owner: HWND, bar: HWND, shade: Option<Shade>, area: RECT, no_game: bool, start: Option<(i32, i32)>, key: bool }

thread_local! {
    static PICK: Cell<Option<Pick>> = const { Cell::new(None) };
    static EXE: RefCell<String> = const { RefCell::new(String::new()) };
    static CANVAS: RefCell<Canvas> = RefCell::new(Canvas::new());
}

pub fn active() -> bool { PICK.get().is_some() }

pub fn start(owner: HWND, exe: String) {
    if active() { return; }
    EXE.replace(exe);
    unsafe {
        let bar = window("PumpBar", WS_EX_NOACTIVATE, 255);
        let key = RegisterHotKey(bar, 1, MOD_NOREPEAT, VK_F4 as u32) != 0;
        PICK.set(Some(Pick { owner, bar, shade: None, area: whole_screen(), no_game: false, start: None, key }));
        let (w, h) = (BAR.0 * 2, BAR.1 * 2);
        SetWindowPos(bar, HWND_TOPMOST, (GetSystemMetrics(SM_CXSCREEN) - w) / 2, 16, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
    }
}

/// Second step: darken the game and wait for a box.
unsafe fn begin() {
    let Some(mut p) = PICK.get().filter(|p| p.shade.is_none()) else { return };
    let hwnd = EXE.with_borrow(|e| game::find_game(e));
    if !hwnd.is_null() {
        if IsIconic(hwnd) != 0 { ShowWindow(hwnd, SW_RESTORE); }
        SetForegroundWindow(hwnd);
    }
    let found = if hwnd.is_null() { None } else { game::game_area(hwnd) };
    p.no_game = found.is_none();
    p.area = found.unwrap_or_else(whole_screen);
    let mut shade = Shade::new(false);
    shade.show(p.area, empty_at(p.area.left, p.area.top), None);
    // Taking the focus pauses the clicker and lets Escape arrive here.
    SetForegroundWindow(shade.dark);
    p.shade = Some(shade);
    PICK.set(Some(p));
    // The bar stays above the dark layer but lets the mouse through.
    SetWindowLongPtrW(p.bar, GWL_EXSTYLE, GetWindowLongPtrW(p.bar, GWL_EXSTYLE) | WS_EX_TRANSPARENT as isize);
    SetWindowPos(p.bar, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    InvalidateRect(p.bar, null(), 0);
}

fn empty_at(x: i32, y: i32) -> RECT { RECT { left: x, top: y, right: x, bottom: y } }

unsafe fn finish(result: Option<RECT>) {
    let Some(p) = PICK.take() else { return };
    if p.key { UnregisterHotKey(p.bar, 1); }
    if let Some(s) = p.shade {
        DestroyWindow(s.dark);
        DestroyWindow(s.frame);
    }
    DestroyWindow(p.bar);
    let packed = result.map_or(usize::MAX, |r| game::to_percent(p.area, r).iter().enumerate().fold(0, |n, (i, &v)| n | (v as usize) << (i * 8)));
    PostMessageW(p.owner, WM_PICKED, packed, p.no_game as isize);
}

unsafe fn paint_bar(hwnd: HWND, p: Pick) {
    CANVAS.with_borrow_mut(|c| {
        draw_bar(c, p.shade.is_some(), p.key);
        GdiFlush();
        let mut ps: PAINTSTRUCT = zeroed();
        let dc = BeginPaint(hwnd, &mut ps);
        SetStretchBltMode(dc, COLORONCOLOR);
        StretchBlt(dc, 0, 0, BAR.0 * 2, BAR.1 * 2, c.dc, 0, 0, BAR.0, BAR.1, SRCCOPY);
        EndPaint(hwnd, &ps);
    });
}

pub fn draw_bar(c: &mut Canvas, drawing: bool, key: bool) {
    c.block(0, 0, BAR.0, BAR.1, PANEL);
    let (text, button) = match (drawing, key) {
        (true, _) => ("Drag a box around the button. Escape cancels.", false),
        (false, true) => ("Get the game ready, then press F4 or click here", true),
        (false, false) => ("Get the game ready, then click here", true),
    };
    if button {
        c.block(4, 5, CANCEL_X - 8, 24, ORANGE);
        c.block(CANCEL_X, 5, BAR.0 - CANCEL_X - 5, 24, PANEL_HI);
        c.line(text, 8, 5, CANCEL_X - 16, 24, INK, false, DT_CENTER);
        c.line("Cancel", CANCEL_X, 5, BAR.0 - CANCEL_X - 5, 24, CREAM, false, DT_CENTER);
    } else {
        c.block(4, 5, BAR.0 - 8, 24, MAT);
        c.line(text, 8, 5, BAR.0 - 16, 24, CREAM, false, DT_CENTER);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(mut p) = PICK.get() else { return DefWindowProcW(hwnd, msg, w, l) };
    let (x, y) = ((l & 0xFFFF) as i16 as i32, (l >> 16 & 0xFFFF) as i16 as i32);
    if hwnd == p.bar {
        match msg {
            WM_PAINT => paint_bar(hwnd, p),
            WM_HOTKEY => begin(),
            WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
            WM_LBUTTONUP => if x / 2 >= CANCEL_X { finish(None) } else { begin() },
            _ => return DefWindowProcW(hwnd, msg, w, l),
        }
        return 0;
    }
    let Some(mut shade) = p.shade.filter(|s| s.dark == hwnd) else { return DefWindowProcW(hwnd, msg, w, l) };
    let a = p.area;
    let (x, y) = ((x + a.left).clamp(a.left, a.right), (y + a.top).clamp(a.top, a.bottom));
    let drawn = p.start.map(|(sx, sy)| RECT { left: x.min(sx), top: y.min(sy), right: x.max(sx), bottom: y.max(sy) });
    match msg {
        WM_LBUTTONDOWN => {
            p.start = Some((x, y));
            PICK.set(Some(p));
            SetCapture(hwnd); // keeps the mouse even where the dark layer has its hole
        }
        WM_MOUSEMOVE => if let Some(r) = drawn {
            shade.show(a, r, None);
            p.shade = Some(shade);
            PICK.set(Some(p));
        },
        WM_LBUTTONUP => {
            p.start = None;
            PICK.set(Some(p));
            ReleaseCapture();
            // Search areas under 20 pixels do not work, and a plain click is not a box.
            match drawn {
                Some(r) if r.right - r.left >= 20 && r.bottom - r.top >= 20 => finish(Some(r)),
                _ => {
                    shade.show(a, empty_at(a.left, a.top), None);
                    p.shade = Some(shade);
                    PICK.set(Some(p));
                }
            }
        }
        WM_RBUTTONUP => finish(None),
        WM_KEYDOWN if w == VK_ESCAPE as usize => finish(None),
        _ => return DefWindowProcW(hwnd, msg, w, l),
    }
    0
}
