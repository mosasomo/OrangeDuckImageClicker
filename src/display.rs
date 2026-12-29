//! A screen that exists only in Windows, for running the game out of sight. It needs the
//! Parsec Virtual Display Driver. The driver removes the screen by itself about a second
//! after this program stops talking to it, so a crash cannot leave the game stranded.
#![allow(dead_code)]
use std::{mem::{size_of, zeroed}, ptr::{null, null_mut}, sync::{atomic::{AtomicBool, Ordering::Relaxed}, Arc}, thread::{sleep, spawn, JoinHandle}, time::Duration};
use windows_sys::{core::GUID, Win32::{Devices::DeviceAndDriverInstallation::*, Foundation::*, Graphics::Gdi::*, Storage::FileSystem::*, System::{Threading::CreateEventW, IO::*}, UI::WindowsAndMessaging::*}};

const ADAPTER: GUID = GUID::from_u128(0x00b41627_04c4_429e_a26e_0265cf50c8fa);
const ADD: u32 = 0x0022e004;
const REMOVE: u32 = 0x0022a008;
const KEEP_ALIVE: u32 = 0x0022a00c;
const NAME: &str = "Parsec Virtual Display Adapter";
pub const HOW_TO_INSTALL: &str = "The fake monitor needs a driver. Run this in a terminal: winget install Parsec.ParsecVDD";

unsafe fn open() -> Option<HANDLE> {
    let set = SetupDiGetClassDevsW(&ADAPTER, null(), null_mut(), DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
    if set == INVALID_HANDLE_VALUE as isize { return None; }
    let mut result = None;
    let mut item: SP_DEVICE_INTERFACE_DATA = zeroed();
    item.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
    if SetupDiEnumDeviceInterfaces(set, null(), &ADAPTER, 0, &mut item) != 0 {
        let mut buf = [0u64; 256]; // aligned space for the variable-length path
        let detail = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
        (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
        if SetupDiGetDeviceInterfaceDetailW(set, &item, detail, 2048, null_mut(), null_mut()) != 0 {
            let h = CreateFileW((&raw const (*detail).DevicePath).cast(), GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, FILE_FLAG_OVERLAPPED, null_mut());
            if h != INVALID_HANDLE_VALUE { result = Some(h); }
        }
    }
    SetupDiDestroyDeviceInfoList(set);
    result
}

unsafe fn command(device: HANDLE, code: u32, data: &[u8]) -> Option<u32> {
    let mut input = [0u8; 32];
    input[..data.len()].copy_from_slice(data);
    let (mut out, mut n) = (0u32, 0u32);
    let mut o: OVERLAPPED = zeroed();
    o.hEvent = CreateEventW(null(), 1, 0, null());
    DeviceIoControl(device, code, input.as_ptr().cast(), 32, (&raw mut out).cast(), 4, null_mut(), &mut o);
    let ok = GetOverlappedResultEx(device, &o, &mut n, 5000, 0) != 0;
    if !ok { CancelIoEx(device, &o); GetOverlappedResult(device, &o, &mut n, 1); }
    CloseHandle(o.hEvent);
    ok.then_some(out)
}

pub fn installed() -> bool {
    unsafe { open().map(|h| CloseHandle(h)).is_some() }
}

fn text(w: &[u16]) -> String { String::from_utf16_lossy(&w[..w.iter().position(|&c| c == 0).unwrap_or(w.len())]) }

/// Device names of the driver's screens, and whether they are part of the desktop.
fn screens() -> Vec<([u16; 32], bool)> {
    let mut list = Vec::new();
    unsafe {
        for i in 0.. {
            let mut d: DISPLAY_DEVICEW = zeroed();
            d.cb = size_of::<DISPLAY_DEVICEW>() as u32;
            if EnumDisplayDevicesW(null(), i, &mut d, 0) == 0 { break; }
            if text(&d.DeviceString) == NAME { list.push((d.DeviceName, d.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP != 0)); }
        }
    }
    list
}

/// Where a screen is on the desktop.
fn area_of(name: &[u16; 32]) -> Option<RECT> {
    unsafe {
        let mut m: DEVMODEW = zeroed();
        m.dmSize = size_of::<DEVMODEW>() as u16;
        if EnumDisplaySettingsW(name.as_ptr(), ENUM_CURRENT_SETTINGS, &mut m) == 0 || m.dmPelsWidth == 0 { return None; }
        let p = m.Anonymous1.Anonymous2.dmPosition;
        Some(RECT { left: p.x, top: p.y, right: p.x + m.dmPelsWidth as i32, bottom: p.y + m.dmPelsHeight as i32 })
    }
}

/// Areas of the driver's screens that are in use now, whichever program added them.
pub fn areas() -> Vec<RECT> { screens().iter().filter(|s| s.1).filter_map(|s| area_of(&s.0)).collect() }

unsafe fn monitor_rects() -> Vec<RECT> {
    unsafe extern "system" fn add(_: HMONITOR, _: HDC, r: *mut RECT, out: LPARAM) -> i32 { (*(out as *mut Vec<RECT>)).push(*r); 1 }
    let mut v: Vec<RECT> = Vec::new();
    EnumDisplayMonitors(null_mut(), null(), Some(add), &mut v as *mut _ as LPARAM);
    v
}

pub struct VirtualScreen { device: usize, index: u32, name: [u16; 32], stop: Arc<AtomicBool>, pinger: Option<JoinHandle<()>> }

impl VirtualScreen {
    /// Adds a screen of the main screen's size.
    pub fn new() -> Result<Self, String> {
        unsafe {
            let device = open().ok_or(HOW_TO_INSTALL)?;
            let (w, h) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
            let real = monitor_rects();
            let before: Vec<_> = screens().into_iter().filter(|s| s.1).map(|s| s.0).collect();
            let Some(index) = command(device, ADD, &[]) else { CloseHandle(device); return Err("The display driver did not answer.".into()); };
            let stop = Arc::new(AtomicBool::new(false));
            let (end, address) = (stop.clone(), device as usize);
            let pinger = spawn(move || while !end.load(Relaxed) {
                command(address as HANDLE, KEEP_ALIVE, &[]);
                sleep(Duration::from_millis(80));
            });
            // From here on, dropping it cleans up.
            let mut screen = VirtualScreen { device: address, index, name: [0; 32], stop, pinger: Some(pinger) };
            for _ in 0..40 {
                sleep(Duration::from_millis(100));
                if let Some((name, _)) = screens().into_iter().find(|s| s.1 && !before.contains(&s.0)) { screen.name = name; break; }
            }
            if screen.name[0] == 0 { return Err("Windows did not add the fake monitor.".into()); }
            // Touching the main screen only at a corner keeps the mouse from wandering onto it.
            let free = |x: i32, y: i32| real.iter().all(|r| x >= r.right || x + w <= r.left || y >= r.bottom || y + h <= r.top);
            let place = [(w, h), (-w, h), (w, -h), (-w, -h)].into_iter().find(|&(x, y)| free(x, y));
            let mut mode: DEVMODEW = zeroed();
            mode.dmSize = size_of::<DEVMODEW>() as u16;
            (mode.dmPelsWidth, mode.dmPelsHeight, mode.dmDisplayFrequency) = (w as u32, h as u32, 60);
            mode.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;
            if let Some((x, y)) = place {
                mode.Anonymous1.Anonymous2.dmPosition = POINTL { x, y };
                mode.dmFields |= DM_POSITION;
            }
            if ChangeDisplaySettingsExW(screen.name.as_ptr(), &mode, null_mut(), CDS_UPDATEREGISTRY, null()) != DISP_CHANGE_SUCCESSFUL {
                mode.dmFields &= !(DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY);
                ChangeDisplaySettingsExW(screen.name.as_ptr(), &mode, null_mut(), CDS_UPDATEREGISTRY, null());
            }
            sleep(Duration::from_millis(300));
            Ok(screen)
        }
    }

    pub fn area(&self) -> Option<RECT> { area_of(&self.name) }
}

impl Drop for VirtualScreen {
    fn drop(&mut self) {
        unsafe {
            command(self.device as HANDLE, REMOVE, &(self.index as u16).to_be_bytes());
            self.stop.store(true, Relaxed);
            if let Some(p) = self.pinger.take() { let _ = p.join(); }
            CloseHandle(self.device as HANDLE);
        }
    }
}

/// A window that was moved to the fake monitor, and how to put it back.
pub struct Moved { hwnd: HWND, rect: RECT, maximised: bool }

fn same(a: &RECT, b: &RECT) -> bool { (a.left, a.top, a.right, a.bottom) == (b.left, b.top, b.right, b.bottom) }

impl Moved {
    pub fn is(&self, hwnd: HWND) -> bool { self.hwnd == hwnd }

    /// Puts the window on the fake monitor, filling it if it filled the main one.
    pub fn new(hwnd: HWND, area: RECT) -> Option<Moved> {
        unsafe {
            if IsIconic(hwnd) != 0 { return None; }
            let mut rect: RECT = zeroed();
            if GetWindowRect(hwnd, &mut rect) == 0 { return None; }
            let maximised = IsZoomed(hwnd) != 0;
            let full = maximised || monitor_rects().iter().any(|m| same(m, &rect));
            if maximised {
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                GetWindowRect(hwnd, &mut rect);
            }
            let (w, h) = if full { (area.right - area.left, area.bottom - area.top) } else { ((rect.right - rect.left).min(area.right - area.left), (rect.bottom - rect.top).min(area.bottom - area.top)) };
            let had_focus = GetForegroundWindow() == hwnd;
            SetWindowPos(hwnd, null_mut(), area.left, area.top, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
            let moved = Moved { hwnd, rect, maximised };
            if had_focus { focus_another(hwnd); }
            Some(moved)
        }
    }

    pub fn put_back(self) {
        unsafe {
            if IsWindow(self.hwnd) == 0 { return; }
            let r = self.rect;
            SetWindowPos(self.hwnd, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            if self.maximised { ShowWindow(self.hwnd, SW_MAXIMIZE); }
        }
    }
}

/// Gives the focus to the next normal window, so typing does not go to a game nobody sees.
unsafe fn focus_another(not: HWND) {
    let mut w = GetTopWindow(null_mut());
    while !w.is_null() {
        let tool = GetWindowLongW(w, GWL_EXSTYLE) as u32 & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) != 0;
        if w != not && !tool && IsWindowVisible(w) != 0 && IsIconic(w) == 0 && GetWindowTextLengthW(w) > 0 { break; }
        w = GetWindow(w, GW_HWNDNEXT);
    }
    SetForegroundWindow(if w.is_null() { GetShellWindow() } else { w });
}

/// Really adds a screen for a moment; run with: cargo test fake_monitor -- --ignored
#[cfg(test)]
#[test]
#[ignore]
fn fake_monitor_comes_and_goes() {
    unsafe { windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2); }
    let count = || unsafe { monitor_rects().len() };
    let rects = || unsafe { monitor_rects().iter().map(|r| (r.left, r.top, r.right, r.bottom)).collect::<Vec<_>>() };
    let before = rects();
    let t = std::time::Instant::now();
    let s = VirtualScreen::new().unwrap();
    let a = s.area().unwrap();
    println!("added in {:?} at {},{} size {}x{}; all: {:?}", t.elapsed(), a.left, a.top, a.right - a.left, a.bottom - a.top, rects());
    assert_eq!(count(), before.len() + 1);
    assert!(rects().contains(&before[0]));
    let t = std::time::Instant::now();
    drop(s);
    while count() > before.len() && t.elapsed() < Duration::from_secs(5) { sleep(Duration::from_millis(50)); }
    println!("removed in {:?}", t.elapsed());
    assert_eq!(rects(), before);
}
