//! A click-through box drawn around the detected button. It never takes focus and is
//! hidden from screen capture, so the detector does not see it.
use std::{mem::zeroed, ptr::{null, null_mut}, sync::atomic::{AtomicU32, Ordering}};
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*};

const MARGIN: i32 = 10;

static COLOR: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_PAINT {
        let mut ps: PAINTSTRUCT = zeroed();
        let dc = BeginPaint(hwnd, &mut ps);
        let brush = CreateSolidBrush(COLOR.load(Ordering::Relaxed));
        FillRect(dc, &ps.rcPaint, brush);
        DeleteObject(brush);
        EndPaint(hwnd, &ps);
        return 0;
    }
    DefWindowProcW(hwnd, msg, w, l)
}

pub struct Overlay { pub hwnd: HWND, shape: (i32, i32, i32), visible: bool }

impl Overlay {
    pub fn new() -> Self {
        unsafe {
            let class: Vec<u16> = "PumpClickerBox\0".encode_utf16().collect();
            let mut wc: WNDCLASSW = zeroed();
            wc.lpfnWndProc = Some(wndproc);
            wc.lpszClassName = class.as_ptr();
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                class.as_ptr(), null(), WS_POPUP, 0, 0, 1, 1, null_mut(), null_mut(), null_mut(), null(),
            );
            SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
            SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
            Overlay { hwnd, shape: (0, 0, 0), visible: false }
        }
    }

    /// Shows the box around a button centred on x,y (screen pixels). Colour is 0x00BBGGRR.
    pub fn show(&mut self, x: i32, y: i32, (w, h): (i32, i32), color: u32, thickness: i32) {
        let (w, h) = (w + 2 * (MARGIN + thickness), h + 2 * (MARGIN + thickness));
        unsafe {
            if (w, h, thickness) != self.shape {
                let frame = CreateRectRgn(0, 0, w, h);
                let hole = CreateRectRgn(thickness, thickness, w - thickness, h - thickness);
                CombineRgn(frame, frame, hole, RGN_DIFF);
                DeleteObject(hole);
                SetWindowRgn(self.hwnd, frame, 0); // Windows owns the region now
                self.shape = (w, h, thickness);
            }
            COLOR.store(color, Ordering::Relaxed);
            SetWindowPos(self.hwnd, HWND_TOPMOST, x - w / 2, y - h / 2, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            RedrawWindow(self.hwnd, null(), null_mut(), RDW_INVALIDATE | RDW_UPDATENOW);
        }
        self.visible = true;
    }

    pub fn hide(&mut self) {
        if self.visible {
            unsafe { ShowWindow(self.hwnd, SW_HIDE); }
            self.visible = false;
        }
    }
}
