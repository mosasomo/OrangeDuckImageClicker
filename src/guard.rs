//! Holds back the user's typing and mouse while the game has the focus for a moment, and
//! hands everything over afterwards, in order, to the window it was meant for.
use std::{mem::{size_of, zeroed}, ptr::null_mut, sync::{mpsc::channel, Mutex}, thread::{spawn, JoinHandle}};
use windows_sys::Win32::{Foundation::*, System::Threading::GetCurrentThreadId, UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*}};

/// Never hold input longer than this, whatever happens.
const LIMIT_MS: u32 = 1500;

#[derive(Default)]
struct Held { inputs: Vec<Input>, dx: i32, dy: i32 }

#[derive(Clone, Copy, Debug, PartialEq)]
enum Input { Key { vk: u16, scan: u16, flags: u32 }, Button { flags: u32, data: u32 } }

static HELD: Mutex<Held> = Mutex::new(Held { inputs: Vec::new(), dx: 0, dy: 0 });

/// Only for tests, which cannot press real keys: treat simulated input with this mark as real.
const TEST_MARK: usize = 0x0D0C_4E57;

unsafe extern "system" fn key_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = &*(l as *const KBDLLHOOKSTRUCT);
        if k.flags & LLKHF_INJECTED == 0 || k.dwExtraInfo == TEST_MARK {
            let mut flags = 0;
            if k.flags & LLKHF_EXTENDED != 0 { flags |= KEYEVENTF_EXTENDEDKEY; }
            if k.flags & LLKHF_UP != 0 { flags |= KEYEVENTF_KEYUP; }
            HELD.lock().unwrap().inputs.push(Input::Key { vk: k.vkCode as u16, scan: k.scanCode as u16, flags });
            return 1;
        }
    }
    CallNextHookEx(null_mut(), code, w, l)
}

unsafe extern "system" fn mouse_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let m = &*(l as *const MSLLHOOKSTRUCT);
        if m.flags & LLMHF_INJECTED == 0 || m.dwExtraInfo == TEST_MARK {
            let mut held = HELD.lock().unwrap();
            let wheel = (m.mouseData >> 16) as i16 as i32 as u32;
            let (flags, data) = match w as u32 {
                WM_MOUSEMOVE => {
                    // The cursor stays put, so each step is relative to where it is now.
                    let mut now: POINT = zeroed();
                    GetCursorPos(&mut now);
                    let (dx, dy) = (m.pt.x - now.x, m.pt.y - now.y);
                    // A huge step means the clicker moved the cursor in between, not the user.
                    if dx.abs() < 150 && dy.abs() < 150 {
                        held.dx += dx;
                        held.dy += dy;
                    }
                    return 1;
                }
                WM_LBUTTONDOWN => (MOUSEEVENTF_LEFTDOWN, 0),
                WM_LBUTTONUP => (MOUSEEVENTF_LEFTUP, 0),
                WM_RBUTTONDOWN => (MOUSEEVENTF_RIGHTDOWN, 0),
                WM_RBUTTONUP => (MOUSEEVENTF_RIGHTUP, 0),
                WM_MBUTTONDOWN => (MOUSEEVENTF_MIDDLEDOWN, 0),
                WM_MBUTTONUP => (MOUSEEVENTF_MIDDLEUP, 0),
                WM_XBUTTONDOWN => (MOUSEEVENTF_XDOWN, m.mouseData >> 16),
                WM_XBUTTONUP => (MOUSEEVENTF_XUP, m.mouseData >> 16),
                WM_MOUSEWHEEL => (MOUSEEVENTF_WHEEL, wheel),
                WM_MOUSEHWHEEL => (MOUSEEVENTF_HWHEEL, wheel),
                _ => return CallNextHookEx(null_mut(), code, w, l),
            };
            held.inputs.push(Input::Button { flags, data });
            return 1;
        }
    }
    CallNextHookEx(null_mut(), code, w, l)
}

fn hand_over() {
    let inputs = std::mem::take(&mut HELD.lock().unwrap().inputs);
    if inputs.is_empty() { return; }
    let list: Vec<INPUT> = inputs.iter().map(|i| unsafe {
        let mut out: INPUT = zeroed();
        match *i {
            Input::Key { vk, scan, flags } => {
                out.r#type = INPUT_KEYBOARD;
                out.Anonymous.ki = KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 };
            }
            Input::Button { flags, data } => {
                out.r#type = INPUT_MOUSE;
                out.Anonymous.mi = MOUSEINPUT { dx: 0, dy: 0, mouseData: data, dwFlags: flags, time: 0, dwExtraInfo: 0 };
            }
        }
        out
    }).collect();
    unsafe { SendInput(list.len() as u32, list.as_ptr(), size_of::<INPUT>() as i32); }
}

pub struct Guard { thread: Option<JoinHandle<()>>, id: u32 }

impl Guard {
    pub fn start() -> Guard {
        *HELD.lock().unwrap() = Held::default();
        let (ready, wait) = channel();
        let thread = spawn(move || unsafe {
            let hooks = [SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_hook), null_mut(), 0), SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), null_mut(), 0)];
            let mut m: MSG = zeroed();
            PeekMessageW(&mut m, null_mut(), 0, 0, PM_NOREMOVE); // creates the message queue
            SetTimer(null_mut(), 0, LIMIT_MS, None);
            let _ = ready.send(GetCurrentThreadId());
            while GetMessageW(&mut m, null_mut(), 0, 0) > 0 && m.message != WM_TIMER {}
            for h in hooks { if !h.is_null() { UnhookWindowsHookEx(h); } }
        });
        let id = wait.recv().unwrap_or(0);
        Guard { thread: Some(thread), id }
    }

    /// How far the user moved the mouse meanwhile.
    pub fn moved(&self) -> (i32, i32) {
        let h = HELD.lock().unwrap();
        (h.dx, h.dy)
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        hand_over(); // first what has collected, while newer input still waits its turn
        unsafe { PostThreadMessageW(self.id, WM_QUIT, 0, 0); }
        if let Some(t) = self.thread.take() { let _ = t.join(); }
        hand_over();
    }
}
